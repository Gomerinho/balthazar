//! `sql!("...")` prepares the statement against the real schema while the crate compiles;
//! `migrations!()` lists the scripts that make that schema. `typegen` includes this file, to check the
//! same way the statements put together from constants. Each of the two says where [`source_dir`] is.

use rusqlite::Connection;
use rusqlite::functions::{Aggregate, Context, FunctionFlags};

use crate::source_dir;

thread_local! {
    static SCHEMA: Result<Connection, String> = open();
}

/// The error SQLite gives for `sql`, or what this code never asks of it, or nothing when it is valid.
/// A migration that fails is reported once, by [`broken_schema`], not at every query.
pub fn check(sql: &str) -> Result<(), String> {
    if let Some(refused) = refused(sql) {
        return Err(refused);
    }
    SCHEMA.with(|schema| match schema {
        Ok(conn) => conn.prepare(sql).map(|_| ()).map_err(|e| e.to_string()),
        Err(_) => Ok(()),
    })
}

/// The words, strings and signs of a statement, words in lower case.
pub fn tokens(sql: &str) -> Vec<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut tokens = Vec::new();
    let mut rest = sql.trim_start();
    while let Some(first) = rest.chars().next() {
        let end = if is_word(first) {
            rest.find(|c| !is_word(c)).unwrap_or(rest.len())
        } else if first == '\'' {
            rest.char_indices()
                .skip(1)
                .find(|(_, c)| *c == '\'')
                .map_or(rest.len(), |(at, _)| at + 1)
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(end);
        tokens.push(token.to_ascii_lowercase());
        rest = after.trim_start();
    }
    tokens
}

/// What SQLite accepts and this code does not.
fn refused(sql: &str) -> Option<String> {
    let tokens = tokens(sql);
    let at = |i: usize| tokens.get(i).map_or("", String::as_str);
    (0..tokens.len()).find_map(|i| match (at(i), at(i + 1)) {
        ("current_timestamp" | "current_date" | "current_time" | "'now'", _) | ("now", "(") => {
            Some(format!(
                "{} reads the machine's clock: bind `state.clock.now()` or `state.clock.today()`",
                at(i)
            ))
        }
        ("sum" | "avg" | "total", "(") if !(at(i + 3) == ")" && is_integer(at(i + 2))) => Some(format!(
            "{}() adds binary floats, and an amount is TEXT: write dec_sum(), and divide with dec_div()",
            at(i)
        )),
        ("as", "real" | "numeric" | "float" | "double" | "decimal") => Some(format!(
            "AS {} makes a binary float of an amount: compare with dec_cmp(), compute with dec_*()",
            at(i + 1)
        )),
        _ => None,
    })
}

/// Whether every column of that name is an INTEGER, like a number of tokens.
fn is_integer(column: &str) -> bool {
    SCHEMA.with(|schema| {
        schema.as_ref().is_ok_and(|conn| {
            conn.query_row(
                "SELECT count(*) > 0 AND count(*) = sum(c.type = 'INTEGER') \
                 FROM sqlite_schema t JOIN pragma_table_info(t.name) c WHERE t.type = 'table' AND c.name = ?1",
                [column],
                |row| row.get(0),
            )
            .unwrap_or_default()
        })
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

    let history = source_dir()?.join("db/history.sql");
    let history = std::fs::read_to_string(history).map_err(|e| e.to_string())?;
    conn.execute_batch(&history).map_err(|e| e.to_string())?;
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
    let dir = source_dir()?.join("db");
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
