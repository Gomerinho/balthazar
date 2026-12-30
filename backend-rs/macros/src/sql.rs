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

/// The table `sql` reads or writes that holds rows of a member, when the statement never names
/// `member_id`: it may then reach another member's rows.
pub fn unscoped(sql: &str) -> Option<String> {
    let words: Vec<&str> = sql
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect();
    if words.contains(&"member_id") {
        return None;
    }
    let tables = words.windows(2).filter(|pair| {
        ["from", "join", "update", "into"].contains(&pair[0].to_ascii_lowercase().as_str())
    });
    SCHEMA.with(|schema| {
        let conn = schema.as_ref().ok()?;
        tables
            .map(|pair| pair[1])
            .find(|table| {
                conn.prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = 'member_id'")
                    .and_then(|mut found| found.exists([table]))
                    .unwrap_or_default()
            })
            .map(str::to_owned)
    })
}

/// Why the migrations do not make a schema, if they do not.
pub fn broken_schema() -> Option<String> {
    SCHEMA.with(|schema| schema.as_ref().err().cloned())
}

/// An empty database at the latest migration, with the functions `db::functions` registers. Only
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
    match inexact(&conn).map_err(|e| e.to_string())? {
        Some(column) => Err(format!(
            "{column} would lose digits: an amount is TEXT, with its decimals in db/decimal.rs"
        )),
        None => Ok(conn),
    }
}

/// The first column SQLite would store as a binary float or round to one.
fn inexact(conn: &Connection) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT t.name || '.' || c.name || ' ' || c.type \
         FROM sqlite_schema t JOIN pragma_table_info(t.name) c WHERE t.type = 'table' \
         AND (c.type LIKE '%REAL%' OR c.type LIKE '%FLOA%' OR c.type LIKE '%DOUB%' \
              OR c.type LIKE '%NUMERIC%' OR c.type LIKE '%DECIMAL%')",
        [],
        |row| row.get(0),
    )
    .optional()
}

/// (version, description, path) of the baseline, then of every `V<n>__<slug>.sql` by number.
pub fn scripts() -> Result<Vec<(u32, String, String)>, String> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let dir = PathBuf::from(root).join("src/db");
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
