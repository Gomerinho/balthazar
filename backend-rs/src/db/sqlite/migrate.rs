//! The migrations: `schema.sql` (version 1, frozen), then every `migrations/V<n>__<slug>.sql` in the
//! order of its number. A database lists what it applied, with checksums, in
//! `picsou_sqlite_migrations`.

use std::collections::BTreeMap;
use std::time::Instant;

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

/// (version, description, script), oldest first.
static SCRIPTS: &[(&str, &str, &str)] = picsou_db_macros::migrations!();

/// Metadata table tracking applied SQLite schema migrations.
pub const HISTORY_TABLE: &str = "picsou_sqlite_migrations";

/// One embedded SQLite migration script.
#[derive(Debug, Clone)]
pub struct SqliteMigration {
    pub version: &'static str,
    pub description: &'static str,
    pub sql: &'static str,
    pub checksum: String,
}

impl SqliteMigration {
    /// SQLite alters a table by building another, dropping the first and renaming. Foreign keys
    /// must be off meanwhile, or the drop deletes the rows that point to it.
    fn rebuilds_a_table(&self) -> bool {
        let words: Vec<&str> = self.sql.split_whitespace().collect();
        words.windows(2).any(|pair| {
            pair[0].eq_ignore_ascii_case("drop") && pair[1].eq_ignore_ascii_case("table")
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SqliteMigrationError {
    #[error("SQLite migration validation failed: {0}")]
    Validation(String),
    #[error("SQLite migration {version} ({description}) failed: {source}")]
    Failed {
        version: String,
        description: String,
        source: rusqlite::Error,
    },
    #[error("SQLite schema verification failed: {0}")]
    Schema(String),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Computes the lowercase SHA-256 hex digest of a migration SQL script (normalizing CRLF to LF so
/// checkouts on any platform hash identically).
pub fn sha256_checksum(sql: &str) -> String {
    let normalized = sql.strip_prefix('\u{feff}').unwrap_or(sql);
    let mut hasher = Sha256::new();
    for line in normalized.lines() {
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

/// Every migration, in the order they apply.
pub fn migrations() -> Vec<SqliteMigration> {
    SCRIPTS
        .iter()
        .map(|&(version, description, sql)| SqliteMigration {
            version,
            description,
            sql,
            checksum: sha256_checksum(sql),
        })
        .collect()
}

/// Applies the pending migrations and returns how many there were.
pub fn migrate(conn: &mut Connection) -> Result<usize, SqliteMigrationError> {
    let local = migrations();
    ensure_history_table(conn)?;
    let applied = applied_map(conn)?;
    validate_applied(&local, &applied)?;

    let mut newly_applied = 0usize;
    for migration in &local {
        if applied.contains_key(migration.version) {
            continue;
        }
        let elapsed_ms = if migration.rebuilds_a_table() {
            apply_table_rebuild(conn, migration)?
        } else {
            apply_transactional(conn, migration)?
        };
        newly_applied += 1;
        tracing::info!(
            "Applied SQLite migration V{} ({}) in {} ms",
            migration.version,
            migration.description,
            elapsed_ms
        );
    }

    Ok(newly_applied)
}

/// Drop-guard that disables `PRAGMA foreign_keys` outside a transaction and unconditionally
/// restores `PRAGMA foreign_keys = ON` even on early error returns or panics.
struct ForeignKeysOffGuard<'a> {
    conn: &'a mut Connection,
    restored: bool,
}

impl<'a> ForeignKeysOffGuard<'a> {
    fn new(conn: &'a mut Connection) -> Result<Self, rusqlite::Error> {
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        Ok(Self {
            conn,
            restored: false,
        })
    }

    fn restore(mut self) -> Result<(), rusqlite::Error> {
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.restored = true;
        Ok(())
    }
}

impl Drop for ForeignKeysOffGuard<'_> {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.conn.pragma_update(None, "foreign_keys", "ON");
        }
    }
}

fn apply_transactional(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(migration.sql)
        .map_err(|source| SqliteMigrationError::Failed {
            version: migration.version.to_owned(),
            description: migration.description.to_owned(),
            source,
        })?;
    let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    record_migration(&tx, migration, elapsed_ms)?;
    tx.commit()?;
    Ok(elapsed_ms)
}

fn apply_table_rebuild(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let fk_guard = ForeignKeysOffGuard::new(conn)?;
    let apply_res = (|| -> Result<i64, SqliteMigrationError> {
        let tx = fk_guard
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(migration.sql)
            .map_err(|source| SqliteMigrationError::Failed {
                version: migration.version.to_owned(),
                description: migration.description.to_owned(),
                source,
            })?;
        let violations = super::query_foreign_key_violations(&tx)?;
        if !violations.is_empty() {
            let details = violations
                .iter()
                .map(|v| {
                    format!(
                        "table={} rowid={:?} parent={} fkid={}",
                        v.table, v.rowid, v.parent, v.fkid
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            tx.rollback()?;
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) failed PRAGMA foreign_key_check: {details}",
                migration.version, migration.description
            )));
        }
        let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        record_migration(&tx, migration, elapsed_ms)?;
        tx.commit()?;
        Ok(elapsed_ms)
    })();
    let restore_res = fk_guard.restore();
    let elapsed_ms = apply_res?;
    restore_res?;
    Ok(elapsed_ms)
}

fn record_migration(
    tx: &rusqlite::Transaction<'_>,
    migration: &SqliteMigration,
    elapsed_ms: i64,
) -> Result<(), rusqlite::Error> {
    tx.execute(
        "INSERT INTO picsou_sqlite_migrations (version, description, checksum, execution_time_ms) \
         VALUES (?1, ?2, ?3, ?4)",
        params![
            migration.version,
            migration.description,
            migration.checksum,
            elapsed_ms
        ],
    )?;
    Ok(())
}

/// Checks that every migration is applied, and that the tables and columns are those an empty
/// database gets from the same migrations.
pub fn verify(conn: &Connection) -> Result<(), SqliteMigrationError> {
    let has_history: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![HISTORY_TABLE],
        |r| r.get(0),
    )?;
    if !has_history {
        return Err(SqliteMigrationError::Validation(
            "picsou_sqlite_migrations table does not exist".into(),
        ));
    }

    let local = migrations();
    let applied = applied_map(conn)?;
    validate_applied(&local, &applied)?;
    for m in &local {
        if !applied.contains_key(m.version) {
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) is pending",
                m.version, m.description
            )));
        }
    }

    let mut reference = Connection::open_in_memory()?;
    super::register_functions(&reference)?;
    migrate(&mut reference)?;
    let expected = introspect_sqlite_schema(&reference)?;
    let actual = introspect_sqlite_schema(conn)?;

    let mut problems = Vec::new();
    for column in expected.keys().filter(|c| !actual.contains_key(c)) {
        problems.push(format!("missing column {}.{}", column.0, column.1));
    }
    for (column, declared) in &actual {
        match expected.get(column) {
            None => problems.push(format!("unexpected column {}.{}", column.0, column.1)),
            Some(wanted) if wanted != declared => problems.push(format!(
                "column {}.{} is {declared}, not {wanted}",
                column.0, column.1
            )),
            Some(_) => {}
        }
    }
    if !problems.is_empty() {
        return Err(SqliteMigrationError::Schema(problems.join("; ")));
    }
    Ok(())
}

/// The declared type of every (table, column) of the application.
pub fn introspect_sqlite_schema(
    conn: &Connection,
) -> Result<BTreeMap<(String, String), String>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT t.name, c.name, c.type FROM sqlite_master t, pragma_table_info(t.name) c \
         WHERE t.type = 'table' AND t.name NOT LIKE 'sqlite_%' AND t.name <> ?1",
    )?;
    stmt.query_map(params![HISTORY_TABLE], |r| {
        Ok(((r.get(0)?, r.get(1)?), r.get(2)?))
    })?
    .collect()
}

fn ensure_history_table(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS picsou_sqlite_migrations (
             version TEXT PRIMARY KEY,
             description TEXT NOT NULL,
             checksum TEXT NOT NULL,
             applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
             execution_time_ms INTEGER NOT NULL
         );",
    )
}

fn applied_map(conn: &Connection) -> Result<BTreeMap<String, (String, String)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT version, description, checksum FROM picsou_sqlite_migrations ORDER BY version",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
        ))
    })?;
    rows.collect()
}

fn validate_applied(
    local: &[SqliteMigration],
    applied: &BTreeMap<String, (String, String)>,
) -> Result<(), SqliteMigrationError> {
    let local_by_ver: BTreeMap<&str, &SqliteMigration> =
        local.iter().map(|m| (m.version, m)).collect();
    let mut errors = Vec::new();

    for (version, (desc, checksum)) in applied {
        let Some(expected) = local_by_ver.get(version.as_str()) else {
            errors.push(format!(
                "applied migration V{version} ({desc}) is not known to this binary"
            ));
            continue;
        };
        if expected.checksum != *checksum {
            errors.push(format!(
                "checksum mismatch for migration V{version}: database has {checksum}, binary expects {}",
                expected.checksum
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(SqliteMigrationError::Validation(errors.join("; ")))
    }
}
