//! The one error of the database layer.

use std::path::PathBuf;

use rusqlite::{ErrorCode, ffi};

pub type Result<T, E = Error> = std::result::Result<T, E>;

type Source = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
#[expect(
    clippy::error_impl_error,
    reason = "read as `db::Error` everywhere, like `std::io::Error`"
)]
pub enum Error {
    #[error("no row matches a query that needs one")]
    RowNotFound,
    /// The writer stayed taken for too long, here or in another process: answered with a 503.
    #[error("SQLite is busy")]
    Busy,
    #[error("the database is closed")]
    Closed,
    #[error("SQLite database is locked by an archive import or maintenance operation: {0}")]
    Locked(PathBuf),
    #[error("SQLite error: {0}")]
    Sqlite(rusqlite::Error),
    #[error("no column {0} in the row")]
    ColumnNotFound(String),
    #[error("cannot decode column {column}: {source}")]
    Column { column: String, source: Source },
    #[error("cannot decode a value: {0}")]
    Decode(Source),
    #[error("SQLite migration error: {0}")]
    Migration(#[from] super::migrate::MigrationError),
    #[error("SQLite filesystem I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
            _ => Self::Sqlite(error),
        }
    }
}

/// Whether `error` is a UNIQUE or PRIMARY KEY violation.
pub fn is_unique_violation(error: &Error) -> bool {
    matches!(error, Error::Sqlite(rusqlite::Error::SqliteFailure(e, _))
        if matches!(e.extended_code.get(), ffi::SQLITE_CONSTRAINT_UNIQUE | ffi::SQLITE_CONSTRAINT_PRIMARYKEY))
}
