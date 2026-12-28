//! `sql!("...")`: prepares the statement against the real schema while the crate compiles.

use std::path::PathBuf;

use rusqlite::Connection;
use rusqlite::functions::{Aggregate, Context, FunctionFlags};

#[allow(dead_code)]
#[path = "../../src/db/sqlite/dialect.rs"]
mod dialect;

thread_local! {
    static SCHEMA: Result<Connection, String> = open();
}

/// The error SQLite gives for `sql`, or nothing when it is valid.
pub fn check(sql: &str) -> Result<(), String> {
    SCHEMA.with(|schema| {
        let conn = schema.as_ref().map_err(Clone::clone)?;
        let translated = dialect::translate_pg_to_sqlite(sql);
        conn.prepare(&translated)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
}

/// An empty database at the latest migration, with the functions `db::sqlite` registers. Only
/// their names and arities matter: nothing runs but the migrations.
fn open() -> Result<Connection, String> {
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    register_functions(&conn).map_err(|e| e.to_string())?;
    conn.pragma_update(None, "foreign_keys", false)
        .map_err(|e| e.to_string())?;

    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let dir = PathBuf::from(root).join("src/db/sqlite");
    let mut migrations = Vec::new();
    for entry in std::fs::read_dir(dir.join("migrations")).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let version = name
            .strip_prefix('V')
            .and_then(|rest| rest.split_once("__"))
            .and_then(|(version, _)| version.parse::<u32>().ok());
        if let Some(version) = version {
            migrations.push((version, path));
        }
    }
    migrations.sort();
    let scripts = std::iter::once(dir.join("schema.sql"))
        .chain(migrations.into_iter().map(|(_, path)| path));
    for path in scripts {
        let script = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        conn.execute_batch(&script)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(conn)
}

struct NullAggregate;

impl Aggregate<(), Option<i64>> for NullAggregate {
    fn init(&self, _: &mut Context<'_>) -> rusqlite::Result<()> {
        Ok(())
    }
    fn step(&self, _: &mut Context<'_>, (): &mut ()) -> rusqlite::Result<()> {
        Ok(())
    }
    fn finalize(&self, _: &mut Context<'_>, _: Option<()>) -> rusqlite::Result<Option<i64>> {
        Ok(None)
    }
}

fn register_functions(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    for (name, arity) in [
        ("dec_add", 2),
        ("dec_sub", 2),
        ("dec_mul", 2),
        ("dec_div", 2),
        ("dec_div", 3),
        ("dec_cmp", 2),
        ("dec_abs", 1),
        ("dec_neg", 1),
        ("dec_round", 2),
        ("now", 0),
        ("pg_least", -1),
        ("pg_greatest", -1),
        ("lower", 1),
        ("upper", 1),
    ] {
        conn.create_scalar_function(name, arity, flags, |_| Ok(None::<i64>))?;
    }
    conn.create_aggregate_function("dec_sum", 1, flags, NullAggregate)
}
