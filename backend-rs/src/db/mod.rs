//! The SQLite database.
//!
//! A query is written `db::query_as(db::sql!("SELECT ... WHERE id = ?1")).bind(id).fetch_one(&db)`: the
//! compiler checks it against the schema. `docs/conventions/database.md` has the rules.

pub mod archive;
pub mod decimal;
mod engine;
mod error;
mod functions;
mod lock;
pub mod migrate;
mod query;
pub mod release_cli;
mod seed;
mod value;

pub use picsou_db_macros::{DbFromRow, sql, sql_any_member};

pub use self::engine::{Db, DbHandle, DbTx, initialize_library};
pub use self::error::{Error, Result, is_unique_violation};
pub(crate) use self::query::values_list;
pub use self::query::{DbExec, DbQuery, query, query_as, query_scalar};
pub(crate) use self::value::string_enum;
pub use self::value::{DbBind, DbDecode, DbFromRow, DbRow, UnknownVariant};

use crate::config::DatabaseConfig;

/// Opens the configured database.
pub async fn connect(config: &DatabaseConfig) -> Result<Db> {
    match config.clone() {
        DatabaseConfig::InMemory => Db::open_in_memory(),
        DatabaseConfig::File(path) => tokio::task::spawn_blocking(move || Db::open(&path))
            .await
            .map_err(|e| Error::Other(format!("blocking SQLite open failed: {e}")))?,
    }
}
