//! `sql!("...")` prepares the statement against the real schema while the crate compiles;
//! `migrations!()` lists the scripts that make that schema.

use std::path::PathBuf;

use rusqlite::Connection;
use rusqlite::functions::{Aggregate, Context, FunctionFlags};

thread_local! {
    static SCHEMA: Result<Connection, String> = open();
}

/// The error SQLite gives for `sql`, or nothing when it is valid. A migration that fails is reported
/// once, by [`broken_schema`], not at every query.
pub fn check(sql: &str) -> Result<(), String> {
    SCHEMA.with(|schema| match schema {
        Ok(conn) => conn.prepare(sql).map(|_| ()).map_err(|e| e.to_string()),
        Err(_) => Ok(()),
    })
}

/// Why the migrations do not make a schema, if they do not.
pub fn broken_schema() -> Option<String> {
    SCHEMA.with(|schema| schema.as_ref().err().cloned())
}

/// An empty database at the latest migration, with the functions `db::sqlite` registers. Only
/// their names and arities matter: nothing runs but the migrations.
fn open() -> Result<Connection, String> {
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    register_functions(&conn).map_err(|e| e.to_string())?;
    conn.pragma_update(None, "foreign_keys", false)
        .map_err(|e| e.to_string())?;

    for (version, _, path) in scripts()? {
        let script = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        conn.execute_batch(&script)
            .map_err(|e| format!("migration {version}: {e}"))?;
    }
    Ok(conn)
}

/// (version, description, path) of the baseline, then of every `V<n>__<slug>.sql` by number.
pub fn scripts() -> Result<Vec<(u32, String, String)>, String> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let dir = PathBuf::from(root).join("src/db/sqlite");
    let baseline = dir.join("schema.sql").to_string_lossy().into_owned();
    let mut scripts = vec![(1, "baseline schema".to_owned(), baseline)];
    for entry in std::fs::read_dir(dir.join("migrations")).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_none_or(|extension| extension != "sql") {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let (version, slug) = name
            .strip_prefix('V')
            .and_then(|rest| rest.split_once("__"))
            .and_then(|(version, slug)| Some((version.parse::<u32>().ok()?, slug)))
            .ok_or_else(|| format!("{name}.sql is not named V<number>__<slug>.sql"))?;
        scripts.push((
            version,
            slug.replace('_', " "),
            path.to_string_lossy().into_owned(),
        ));
    }
    scripts.sort();
    if let Some(pair) = scripts.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!("two migrations have number {}", pair[0].0));
    }
    Ok(scripts)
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
        ("least", -1),
        ("greatest", -1),
        ("lower", 1),
        ("upper", 1),
    ] {
        conn.create_scalar_function(name, arity, flags, |_| Ok(None::<i64>))?;
    }
    conn.create_aggregate_function("dec_sum", 1, flags, NullAggregate)
}
