//! Embedded `SQLite` database layer and its query builders.

pub mod archive;
pub mod args;
#[cfg(test)]
mod clock_guard;
pub mod query;
pub mod release_cli;
pub mod row;
pub mod schema;
pub mod sqlite;

pub use picsou_db_macros::{DbEnum, DbFromRow};

pub use self::args::{DbArgs, DbBind};
pub use self::query::{DbExec, DbQuery, DbQueryAs, DbQueryResult, DbQueryScalar};
pub use self::row::{DbDecode, DbFromRow, DbIndex, DbRow};

use crate::config::{Config, DatabaseConfig, SqliteTarget};
use crate::db::sqlite::error::sqlite_err_to_sqlx;
use crate::db::sqlite::{SqliteConn, SqliteDb, SqliteHandle, SqliteTx};

/// Numbered placeholders for a multi-row VALUES clause. Data is always bound separately.
pub(crate) fn values_list(rows: usize, columns: usize) -> String {
    use std::fmt::Write;
    let mut sql = String::new();
    for row in 0..rows {
        if row > 0 {
            sql.push(',');
        }
        sql.push('(');
        for col in 1..=columns {
            if col > 1 {
                sql.push(',');
            }
            write!(sql, "${}", row * columns + col).unwrap();
        }
        sql.push(')');
    }
    sql
}

/// Database handle.
#[derive(Clone, Debug)]
pub enum Db {
    Sqlite(SqliteDb),
}

impl From<SqliteDb> for Db {
    fn from(db: SqliteDb) -> Self {
        Self::Sqlite(db)
    }
}

impl Db {
    /// Starts a database transaction (`BEGIN IMMEDIATE`).
    pub async fn begin(&self) -> Result<DbTx<'_>, sqlx::Error> {
        match self {
            Self::Sqlite(sq) => Ok(DbTx::Sqlite(sq.begin().await?)),
        }
    }

    /// Starts a read-only transaction that sees the database as it was at its first read, for a
    /// read that lasts (the data export): a WAL snapshot on a reader, which leaves the writer to
    /// everyone else for as long as it stays open.
    pub async fn begin_read(&self) -> Result<DbTx<'_>, sqlx::Error> {
        match self {
            Self::Sqlite(sq) => Ok(DbTx::Sqlite(sq.begin_read().await?)),
        }
    }

    /// Acquires the serialized writer handle.
    pub async fn acquire(&self) -> Result<DbConn, sqlx::Error> {
        match self {
            Self::Sqlite(sq) => Ok(DbConn::Sqlite(sq.acquire().await?)),
        }
    }

    /// Returns a pooled [`DbHandle`] that dispatches each statement through the pool without
    /// pinning a connection (or acquiring SQLite's `writer_gate`) across awaits or external I/O.
    ///
    /// Prefer this over [`Db::acquire`] in read-only handlers and helpers that call external HTTP
    /// services or re-entrant `&Db` readers (such as `PriceRead` / `IntradayPrices`).
    pub fn pool_handle(&self) -> DbHandle<'_> {
        DbHandle::Pool(self)
    }

    /// Executes a raw SQL script (possibly containing multiple semicolon-separated statements),
    /// translated by `db::sqlite::dialect`.
    pub async fn execute_batch(&self, sql: &str) -> Result<(), sqlx::Error> {
        match self {
            Self::Sqlite(sq) => sq.execute_batch(sql).await,
        }
    }

    /// Returns a stable identifier for this database instance (file path or in-memory identity).
    pub fn identifier(&self) -> String {
        match self {
            Self::Sqlite(sq) => sq.identifier(),
        }
    }

    /// Gracefully closes the database (drains WAL readers and checkpoints WAL).
    pub async fn close(&self) {
        match self {
            Self::Sqlite(sq) => sq.close().await,
        }
    }
}

/// Active transaction or nested savepoint.
///
/// Rolls back automatically on `Drop` if [`DbTx::commit`] was not called.
pub enum DbTx<'a> {
    Sqlite(SqliteTx<'a>),
}

impl<'a> DbTx<'a> {
    /// Starts a nested savepoint inside this transaction (`SAVEPOINT`).
    pub async fn begin(&mut self) -> Result<DbTx<'_>, sqlx::Error> {
        match self {
            Self::Sqlite(tx) => Ok(DbTx::Sqlite(tx.begin().await?)),
        }
    }

    /// Commits the transaction or releases the nested savepoint.
    pub async fn commit(self) -> Result<(), sqlx::Error> {
        match self {
            Self::Sqlite(tx) => tx.commit().await,
        }
    }

    /// Explicitly rolls back the transaction or rolls back to the nested savepoint.
    pub async fn rollback(self) -> Result<(), sqlx::Error> {
        match self {
            Self::Sqlite(tx) => tx.rollback().await,
        }
    }
}

/// Acquired connection handle returned by [`Db::acquire`].
pub enum DbConn {
    Sqlite(SqliteConn),
}

impl DbConn {
    /// Starts a transaction on this acquired connection.
    pub async fn begin(&mut self) -> Result<DbTx<'_>, sqlx::Error> {
        match self {
            Self::Sqlite(conn) => Ok(DbTx::Sqlite(conn.begin().await?)),
        }
    }
}

/// Borrowed mutable handle to any active connection or transaction (`&mut DbConn`, `&mut DbTx`),
/// for multi-statement repository helpers and `#[async_trait]` seams: pass `&mut *conn` to nested helpers or `db::query*`, and call
/// `conn.begin().await?` for nested transactions / savepoints.
pub enum DbHandle<'a> {
    Sqlite(SqliteHandle<'a>),
    Pool(&'a Db),
}

impl<'a> DbHandle<'a> {
    /// Starts a transaction (if not yet inside one) or a nested `SAVEPOINT` (if already inside
    /// a transaction).
    pub async fn begin(&mut self) -> Result<DbTx<'_>, sqlx::Error> {
        match self {
            Self::Sqlite(handle) => Ok(DbTx::Sqlite(handle.begin().await?)),
            Self::Pool(db) => db.begin().await,
        }
    }
}

/// Converts a mutable connection or transaction into a borrowed [`DbHandle`].
pub trait AsDbHandle {
    fn as_handle(&mut self) -> DbHandle<'_>;
}

impl AsDbHandle for DbConn {
    fn as_handle(&mut self) -> DbHandle<'_> {
        match self {
            Self::Sqlite(conn) => DbHandle::Sqlite(conn.handle()),
        }
    }
}

impl AsDbHandle for DbTx<'_> {
    fn as_handle(&mut self) -> DbHandle<'_> {
        match self {
            Self::Sqlite(tx) => DbHandle::Sqlite(tx.handle()),
        }
    }
}

impl AsDbHandle for DbHandle<'_> {
    fn as_handle(&mut self) -> DbHandle<'_> {
        match self {
            Self::Sqlite(handle) => DbHandle::Sqlite(SqliteHandle::reborrow(handle)),
            Self::Pool(db) => DbHandle::Pool(db),
        }
    }
}

/// Constructs an untyped SQL query.
pub fn query(sql: &str) -> DbQuery<'_> {
    DbQuery::new(sql)
}

/// Constructs a typed SQL query mapping rows via [`DbFromRow`].
pub fn query_as<T: DbFromRow>(sql: &str) -> DbQueryAs<'_, T> {
    DbQueryAs::new(sql)
}

/// Constructs a single-column SQL query decoding column 0 via [`DbDecode`].
pub fn query_scalar<T: DbDecode>(sql: &str) -> DbQueryScalar<'_, T> {
    DbQueryScalar::new(sql)
}

/// Returns `true` if `err` is a UNIQUE or PRIMARY KEY constraint violation
/// (`SQLITE_CONSTRAINT_UNIQUE` / `SQLITE_CONSTRAINT_PRIMARYKEY`).
pub fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(|e| e.is_unique_violation())
}

/// Returns `true` if `err` is a FOREIGN KEY constraint violation
/// (`SQLITE_CONSTRAINT_FOREIGNKEY`).
pub fn is_foreign_key_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .is_some_and(|e| e.is_foreign_key_violation())
}

/// Opens the database configured on [`Config`].
pub async fn db_connect(config: &Config) -> Result<Db, sqlx::Error> {
    connect_db(&config.database).await
}

/// Opens the database named by [`DatabaseConfig`].
pub async fn connect_db(db_cfg: &DatabaseConfig) -> Result<Db, sqlx::Error> {
    let DatabaseConfig::Sqlite(target) = db_cfg;
    let sq = match target {
        SqliteTarget::InMemory => SqliteDb::open_in_memory().map_err(sqlite_err_to_sqlx)?,
        SqliteTarget::File(path) => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || SqliteDb::open(&path))
                .await
                .map_err(|e| sqlx::Error::Protocol(format!("blocking SQLite open failed: {e}")))?
                .map_err(sqlite_err_to_sqlx)?
        }
    };
    Ok(Db::Sqlite(sq))
}

/// Helper macro implementing [`DbBind`] (owned & borrowed) and [`DbDecode`] for string-backed
/// enums that already implement `as_str(self) -> &'static str` and `FromStr` (such as
/// `ledger::model::string_enum!`).
#[macro_export]
macro_rules! impl_db_string_enum {
    ($name:ty) => {
        impl $crate::db::DbBind for $name {
            fn to_sqlite_value(&self) -> ::rusqlite::types::Value {
                ::rusqlite::types::Value::Text(self.as_str().to_owned())
            }
        }

        impl $crate::db::DbBind for &$name {
            fn to_sqlite_value(&self) -> ::rusqlite::types::Value {
                ::rusqlite::types::Value::Text(self.as_str().to_owned())
            }
        }

        impl $crate::db::DbDecode for $name {
            fn decode_sqlite(
                value: &::rusqlite::types::Value,
            ) -> ::core::result::Result<Self, ::sqlx::Error> {
                match value {
                    ::rusqlite::types::Value::Text(raw) => raw
                        .parse::<$name>()
                        .map_err(|err| ::sqlx::Error::Decode(::std::boxed::Box::new(err))),
                    other => ::core::result::Result::Err(::sqlx::Error::Decode(
                        ::std::boxed::Box::new(::std::io::Error::new(
                            ::std::io::ErrorKind::InvalidData,
                            ::std::format!(
                                "expected SQLite TEXT for {}, got {:?}",
                                ::core::stringify!($name),
                                other
                            ),
                        )),
                    )),
                }
            }
        }
    };
}

pub use crate::impl_db_string_enum;
