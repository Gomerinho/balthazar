//! The connections: one writer, a few WAL readers, and the transactions on them.
//!
//! `rusqlite` is synchronous, so every statement runs on Tokio's blocking pool. Writes and
//! transactions (`BEGIN IMMEDIATE`, nested ones as savepoints) go one at a time, behind an async mutex:
//! waiting for the writer never blocks a thread. A `SELECT` outside a transaction takes a read-only
//! connection. A database in memory has one connection for everything.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};

use super::error::{Error, Result};
use super::{decimal, functions, lock, migrate, seed};

/// Sets up the SQLite library before the first connection of the process is opened. SQLite does
/// it on the first call that needs it, and threads making that first call together can crash the
/// process: seen on arm64, about once in 500 runs, when several tests opened their first database
/// at the same instant. Every place that opens a connection calls this first.
#[expect(
    unsafe_code,
    reason = "rusqlite has no safe call to set up the library ahead of the first connection"
)]
pub fn initialize_library() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: the call takes no argument and the `Once` makes it the only one in flight.
        unsafe {
            rusqlite::ffi::sqlite3_initialize();
        }
    });
}

/// Statements kept compiled per connection. rusqlite's default (16) is smaller than the distinct
/// queries of a single dashboard read, so every request recompiled most of them.
const PREPARED_STATEMENT_CACHE_CAPACITY: usize = 256;

/// Default `PRAGMA busy_timeout` in milliseconds.
const BUSY_TIMEOUT_MS: u32 = 5_000;

/// Per-connection SQLite page cache ceiling (`-16384` = 16 MiB, negative = KiB).
/// Bounds memory growth while avoiding repeated disk reads on larger personal ledgers.
const CACHE_SIZE_KIB: i32 = -16_384;

/// Maximum time a task waits to acquire the serialized SQLite `writer_gate` before failing fast
/// with [`Error::Busy`] instead of hanging indefinitely on a re-entrant write lock.
const WRITER_GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum number of concurrent read-only WAL connections for file-backed SQLite databases.
const MAX_READ_CONNECTIONS: u32 = 4;
/// Read snapshots open at once (Db::begin_read). They last as long as their reader takes, so
/// they have slots of their own: a slow one never takes a connection from the read pool.
const MAX_READ_SNAPSHOTS: u32 = 4;

/// One row reported by `PRAGMA foreign_key_check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKeyViolation {
    pub table: String,
    pub rowid: Option<i64>,
    pub parent: String,
    pub fkid: i64,
}

/// Physical and referential integrity report for a SQLite database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityReport {
    pub integrity_ok: bool,
    pub integrity_messages: Vec<String>,
    pub foreign_key_violations: Vec<ForeignKeyViolation>,
}

/// The read-only connections, opened as they are needed.
struct Readers {
    path: PathBuf,
    slots: Arc<Semaphore>,
    snapshots: Arc<Semaphore>,
    idle: Mutex<Vec<Connection>>,
}

impl Readers {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            slots: Arc::new(Semaphore::new(MAX_READ_CONNECTIONS as usize)),
            snapshots: Arc::new(Semaphore::new(MAX_READ_SNAPSHOTS as usize)),
            idle: Mutex::default(),
        }
    }

    fn open(path: &Path) -> Result<Connection> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        initialize_library();
        let conn = Connection::open_with_flags(path, flags)?;
        conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
        conn.set_prepared_statement_cache_capacity(PREPARED_STATEMENT_CACHE_CAPACITY);
        functions::register(&conn)?;
        Ok(conn)
    }

    async fn run<F, T>(self: &Arc<Self>, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let slot = take(&self.slots).await?;
        let readers = Arc::clone(self);
        blocking(move || {
            let _slot = slot;
            let idle = readers.idle.lock().map_err(poisoned)?.pop();
            let conn = idle.map_or_else(|| Self::open(&readers.path), Ok)?;
            let result = f(&conn);
            if let Ok(mut idle) = readers.idle.lock() {
                idle.push(conn);
            }
            result
        })
        .await
    }

    /// Waits for every reader to finish, then closes them: an open one holds a WAL snapshot, and
    /// the shutdown checkpoint could not empty the WAL.
    async fn close(&self) {
        let _all = self.slots.acquire_many(MAX_READ_CONNECTIONS).await;
        let _snapshots = self.snapshots.acquire_many(MAX_READ_SNAPSHOTS).await;
        self.slots.close();
        self.snapshots.close();
        if let Ok(mut idle) = self.idle.lock() {
            idle.clear();
        }
    }
}

async fn take(slots: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit> {
    let slot = Arc::clone(slots).acquire_owned().await;
    slot.map_err(|_| Error::Closed)
}

fn poisoned<E>(_: E) -> Error {
    Error::Other("SQLite connection mutex poisoned".to_owned())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Other(format!("blocking SQLite task failed: {e}")))?
}

/// The database. Cloning it is cheap: every clone shares the same connections.
#[derive(Clone)]
pub struct Db {
    writer: Arc<Mutex<Connection>>,
    writer_gate: Arc<tokio::sync::Mutex<()>>,
    readers: Option<Arc<Readers>>,
    path: Option<PathBuf>,
    _lock_file: Option<Arc<std::fs::File>>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Db {
    /// Opens the file, or creates it, readable by its owner only.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let lock_file = lock::try_lock_db_shared(path)?;
        #[cfg(unix)]
        ensure_private_file(path)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        initialize_library();
        let conn = Connection::open_with_flags(path, flags)?;
        configure_writer(&conn, true)?;
        #[cfg(unix)]
        restrict_sqlite_permissions(path)?;
        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            writer_gate: Arc::default(),
            readers: Some(Arc::new(Readers::new(path.to_path_buf()))),
            path: Some(path.to_path_buf()),
            _lock_file: lock_file.map(Arc::new),
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        initialize_library();
        let conn = Connection::open_in_memory()?;
        configure_writer(&conn, false)?;
        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            writer_gate: Arc::default(),
            readers: None,
            path: None,
            _lock_file: None,
        })
    }

    /// The writer connection itself, for synchronous code that runs alone: startup, `picsou migrate`,
    /// an archive. It does not wait its turn, so it could land inside a request's transaction.
    pub fn with_conn<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        f(&mut *self.writer.lock().map_err(poisoned)?)
    }

    /// Applies the pending migrations and returns how many there were.
    pub fn migrate(&self) -> Result<usize> {
        let applied = self.with_conn(|conn| {
            let applied = migrate::migrate(conn)?;
            decimal::install_write_rounding(conn)?;
            Ok(applied)
        })?;
        #[cfg(unix)]
        if let Some(path) = &self.path {
            restrict_sqlite_permissions(path)?;
        }
        Ok(applied)
    }

    /// Adds the reference rows (`seed.rs`) that are missing.
    pub fn ensure_seeded(&self) -> Result<()> {
        self.with_conn(seed::ensure_seeded)
    }

    /// Checks that every migration is applied and that the tables are the ones they create.
    pub fn verify_schema(&self) -> Result<()> {
        self.with_conn(|conn| Ok(migrate::verify(conn)?))
    }

    /// Runs `PRAGMA integrity_check` and `PRAGMA foreign_key_check`.
    pub fn check_integrity(&self) -> Result<IntegrityReport> {
        self.with_conn(|conn| {
            let integrity_messages = query_integrity_messages(conn)?;
            let foreign_key_violations = query_foreign_key_violations(conn)?;
            Ok(IntegrityReport {
                integrity_ok: integrity_messages == ["ok"],
                integrity_messages,
                foreign_key_violations,
            })
        })
    }

    /// Starts a write transaction. It holds the only writer until it commits, or is dropped, which
    /// rolls it back: no network call while it is open.
    pub async fn begin(&self) -> Result<DbTx<'_>> {
        let gate = self.wait_for_writer().await?;
        DbTx::open(
            &self.writer,
            "BEGIN IMMEDIATE",
            0,
            Hold::Writer { _gate: gate },
        )
        .await
    }

    /// Starts a read-only transaction that sees the database as it was at its first read, for a
    /// read that lasts (the data export). It has a reader of its own and leaves the writer free.
    pub async fn begin_read(&self) -> Result<DbTx<'_>> {
        let Some(readers) = &self.readers else {
            return self.begin().await;
        };
        let slot = take(&readers.snapshots).await?;
        let path = readers.path.clone();
        let conn = Arc::new(Mutex::new(blocking(move || Readers::open(&path)).await?));
        DbTx::open(&conn, "BEGIN", 0, Hold::Snapshot { _slot: slot }).await
    }

    /// A [`DbHandle`] outside any transaction: each statement takes a connection for itself and gives
    /// it back, so a network call between two of them holds nothing.
    pub fn pool_handle(&self) -> DbHandle<'_> {
        DbHandle::Pool(self)
    }

    /// Waits for the statements under way, then empties the WAL into the file.
    pub async fn close(&self) {
        let gate = self.wait_for_writer().await;
        if let Err(error) = &gate {
            tracing::warn!("closing SQLite without a checkpoint: {error}");
        }
        if let Some(readers) = &self.readers {
            readers.close().await;
        }
        if gate.is_ok() && self.path.is_some() {
            // Not `on_connection`: it would skip the checkpoint if the shutdown stops waiting.
            let writer = Arc::clone(&self.writer);
            drop(
                blocking(move || {
                    let conn = writer.lock().map_err(poisoned)?;
                    Ok(conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?)
                })
                .await,
            );
        }
    }

    async fn wait_for_writer(&self) -> Result<OwnedMutexGuard<()>> {
        let gate = Arc::clone(&self.writer_gate).lock_owned();
        tokio::time::timeout(WRITER_GATE_TIMEOUT, gate).await.map_err(|_| {
            tracing::error!(
                "the SQLite writer stayed taken for {} s: a transaction inside another, or one that lasts",
                WRITER_GATE_TIMEOUT.as_secs()
            );
            Error::Busy
        })
    }

    pub(super) async fn on_writer<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let _gate = self.wait_for_writer().await?;
        on_connection(&self.writer, f).await
    }

    pub(super) async fn on_reader<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
        T: Send + 'static,
    {
        match &self.readers {
            Some(readers) => readers.run(f).await,
            None => self.on_writer(f).await,
        }
    }
}

/// What an open transaction keeps until it ends.
enum Hold {
    Writer {
        _gate: OwnedMutexGuard<()>,
    },
    /// One of the snapshot slots, which a shutdown waits for before its checkpoint.
    Snapshot {
        _slot: OwnedSemaphorePermit,
    },
    /// Nothing: a savepoint, inside the transaction it borrows.
    Parent,
}

/// An open transaction, or a savepoint inside one. Dropped without [`DbTx::commit`], it rolls back.
pub struct DbTx<'a> {
    conn: Arc<Mutex<Connection>>,
    /// 0 for the transaction, then one more per savepoint.
    depth: usize,
    finished: bool,
    _hold: Hold,
    _parent: PhantomData<&'a mut ()>,
}

impl DbTx<'_> {
    async fn open(
        conn: &Arc<Mutex<Connection>>,
        statement: &str,
        depth: usize,
        hold: Hold,
    ) -> Result<Self> {
        open_transaction(conn, statement.to_owned(), undo(depth)).await?;
        Ok(Self {
            conn: Arc::clone(conn),
            depth,
            finished: false,
            _hold: hold,
            _parent: PhantomData,
        })
    }

    /// Starts a savepoint: it can roll back without losing what the transaction did before it.
    pub async fn begin(&mut self) -> Result<DbTx<'_>> {
        savepoint(&self.conn, self.depth + 1).await
    }

    /// This transaction, for a function that takes a [`DbHandle`].
    pub fn as_handle(&mut self) -> DbHandle<'_> {
        DbHandle::Transaction {
            conn: &self.conn,
            depth: self.depth,
        }
    }

    pub async fn commit(mut self) -> Result<()> {
        let sql = match self.depth {
            0 => "COMMIT".to_owned(),
            depth => format!("RELEASE SAVEPOINT picsou_sp_{depth}"),
        };
        on_connection(&self.conn, move |c| Ok(c.execute_batch(&sql)?)).await?;
        self.finished = true;
        Ok(())
    }

    pub async fn rollback(mut self) -> Result<()> {
        let sql = undo(self.depth);
        let result = on_connection(&self.conn, move |c| Ok(c.execute_batch(&sql)?)).await;
        self.finished = true;
        result
    }

    pub(super) fn connection(&self) -> &Arc<Mutex<Connection>> {
        &self.conn
    }
}

impl Drop for DbTx<'_> {
    fn drop(&mut self) {
        // The rollback ends before `_hold` frees the writer for the next one.
        if !self.finished
            && let Ok(conn) = self.conn.lock()
        {
            drop(conn.execute_batch(&undo(self.depth)));
        }
    }
}

/// The database or an open transaction, for a function that runs several statements and serves both.
pub enum DbHandle<'a> {
    Pool(&'a Db),
    Transaction {
        conn: &'a Arc<Mutex<Connection>>,
        depth: usize,
    },
}

impl DbHandle<'_> {
    /// Starts a transaction, or a savepoint when already in one.
    pub async fn begin(&mut self) -> Result<DbTx<'_>> {
        match self {
            Self::Pool(db) => db.begin().await,
            Self::Transaction { conn, depth } => savepoint(conn, *depth + 1).await,
        }
    }
}

async fn savepoint<'a>(conn: &Arc<Mutex<Connection>>, depth: usize) -> Result<DbTx<'a>> {
    let statement = format!("SAVEPOINT picsou_sp_{depth}");
    DbTx::open(conn, &statement, depth, Hold::Parent).await
}

fn undo(depth: usize) -> String {
    match depth {
        0 => "ROLLBACK".to_owned(),
        _ => {
            format!("ROLLBACK TO SAVEPOINT picsou_sp_{depth}; RELEASE SAVEPOINT picsou_sp_{depth};")
        }
    }
}

/// Tells a statement queued on the blocking pool that the future awaiting it was dropped (a
/// client that disconnected, a timeout, a shutdown).
#[derive(Default)]
struct CallerPresence(Arc<AtomicBool>);

impl CallerPresence {
    fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0)
    }
}

impl Drop for CallerPresence {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Runs `f` on the blocking pool with this connection. A statement whose caller went away before it
/// reached the connection is skipped: run later, it would land after the rollback of its
/// transaction, or inside the transaction of whoever took the writer next.
pub(super) async fn on_connection<F, T>(conn: &Arc<Mutex<Connection>>, f: F) -> Result<T>
where
    F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    let caller = CallerPresence::default();
    let gone = caller.flag();
    let conn = Arc::clone(conn);
    blocking(move || {
        let conn = conn.lock().map_err(poisoned)?;
        if gone.load(Ordering::SeqCst) {
            return Err(Error::Other(
                "SQLite statement abandoned: its caller went away before it ran".to_owned(),
            ));
        }
        f(&conn)
    })
    .await
}

/// Undoes a `BEGIN` or a `SAVEPOINT` whose caller went away before it received its
/// [`DbTx`]. Left open on the one writer connection, it would refuse every later
/// transaction and keep every later write uncommitted.
struct UndoUnlessHandedOver {
    conn: Arc<Mutex<Connection>>,
    opened: Arc<AtomicBool>,
    undo: String,
    handed_over: bool,
}

impl Drop for UndoUnlessHandedOver {
    fn drop(&mut self) {
        if self.handed_over {
            return;
        }
        // The statement sets `opened` while it holds the connection, so once the lock is ours
        // the flag says whether there is something to undo.
        if let Ok(conn) = self.conn.lock()
            && self.opened.load(Ordering::SeqCst)
        {
            drop(conn.execute_batch(&self.undo));
        }
    }
}

async fn open_transaction(
    conn: &Arc<Mutex<Connection>>,
    statement: String,
    undo: String,
) -> Result<()> {
    let opened = Arc::new(AtomicBool::new(false));
    let mut guard = UndoUnlessHandedOver {
        conn: Arc::clone(conn),
        opened: Arc::clone(&opened),
        undo,
        handed_over: false,
    };
    let result = on_connection(conn, move |c| {
        c.execute_batch(&statement)?;
        opened.store(true, Ordering::SeqCst);
        Ok(())
    })
    .await;
    guard.handed_over = true;
    result
}

/// Applies Picsou's mandatory PRAGMAs and registers all exact decimal SQLite functions plus `now()`,
/// `least`/`greatest`, and Unicode `lower`/`upper`.
fn configure_writer(conn: &Connection, enable_wal: bool) -> Result<()> {
    conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS)?;
    conn.set_prepared_statement_cache_capacity(PREPARED_STATEMENT_CACHE_CAPACITY);
    if enable_wal {
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::Other(format!(
                "SQLite WAL journal_mode did not activate (got {mode})"
            )));
        }
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;

    let fk_enabled: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    if fk_enabled != 1 {
        return Err(Error::Other(
            "SQLite foreign_keys pragma did not activate".to_owned(),
        ));
    }

    functions::register(conn)?;
    Ok(())
}

#[cfg(unix)]
fn ensure_private_file(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// Restricts the SQLite database file and any `-wal`/`-shm` sidecars to owner-only (`0o600`).
#[cfg(unix)]
pub(crate) fn restrict_sqlite_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::Permissions::from_mode(0o600);
    if path.exists() {
        std::fs::set_permissions(path, mode.clone())?;
    }
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        let sidecar_path = PathBuf::from(sidecar);
        if sidecar_path.exists() {
            std::fs::set_permissions(&sidecar_path, mode.clone())?;
        }
    }
    Ok(())
}

pub(crate) fn query_integrity_messages(conn: &Connection) -> Result<Vec<String>, rusqlite::Error> {
    let mut stmt = conn.prepare("PRAGMA integrity_check")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

pub(crate) fn query_foreign_key_violations(
    conn: &Connection,
) -> Result<Vec<ForeignKeyViolation>, rusqlite::Error> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let rows = stmt.query_map([], |r| {
        Ok(ForeignKeyViolation {
            table: r.get(0)?,
            rowid: r.get(1)?,
            parent: r.get(2)?,
            fkid: r.get(3)?,
        })
    })?;
    rows.collect()
}
