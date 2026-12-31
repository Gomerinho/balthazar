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

/// The words, strings and signs of a statement, words in lower case, comments left out. A quoted name
/// is the name.
pub fn tokens(sql: &str) -> Vec<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut tokens = Vec::new();
    let mut rest = sql.trim_start();
    while let Some(first) = rest.chars().next() {
        let comment = [("--", "\n"), ("/*", "*/")]
            .into_iter()
            .find_map(|(start, end)| Some((rest.strip_prefix(start)?, end)));
        if let Some((inside, end)) = comment {
            rest = inside.split_once(end).map_or("", |(_, after)| after);
            rest = rest.trim_start();
            continue;
        }
        let to_closing = |close| {
            rest.char_indices()
                .skip(1)
                .find(|(_, c)| *c == close)
                .map_or(rest.len(), |(at, _)| at + 1)
        };
        let end = match first {
            '\'' | '"' | '`' => to_closing(first),
            '[' => to_closing(']'),
            _ if is_word(first) => rest.find(|c| !is_word(c)).unwrap_or(rest.len()),
            _ => first.len_utf8(),
        };
        let (token, after) = rest.split_at(end);
        let token = token.trim_matches(['"', '`', '[', ']']);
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

/// The table holding rows of a member that `sql` may reach for another member. A table holds them when
/// it has `member_id`, or goes with a row of such a table (`ON DELETE CASCADE`, transitively). To be
/// safe:
/// - each SELECT, UPDATE and DELETE, a sub-query or a CTE as well as the whole, compares `member_id`
///   in its own `WHERE` or `ON`, on every side of an `OR`;
/// - an INSERT names `member_id` in its columns, and its `DO UPDATE` in the conflict target or in a
///   `WHERE`: a key that several members can share would overwrite the row of another.
///
/// A table without `member_id` is also safe when that `WHERE` or `ON` has, on every side of an `OR`,
/// an `EXISTS (SELECT ...)` or a `column IN (SELECT ...)` whose sub-query is itself filtered; never
/// with `NOT`. An INSERT into it cannot name `member_id`: it is safe as an INSERT ... SELECT from a
/// filtered query.
pub fn unscoped(sql: &str) -> Option<String> {
    let nodes = nodes(&mut tokens(sql).into_iter());
    let mut ctes = Vec::new();
    named_queries(&nodes, &mut ctes);
    in_queries(&nodes, &ctes)
}

enum Node {
    Word(String),
    Group(Vec<Node>),
}

impl Node {
    fn word(&self) -> &str {
        match self {
            Self::Word(word) => word,
            Self::Group(_) => "",
        }
    }

    fn is_query(&self) -> bool {
        matches!(self, Self::Group(inside)
            if ["select", "with", "values"].contains(&word(inside, 0)))
    }
}

/// The word at `at`, empty when there is none or a group.
fn word(nodes: &[Node], at: usize) -> &str {
    nodes.get(at).map_or("", Node::word)
}

fn nodes(tokens: &mut impl Iterator<Item = String>) -> Vec<Node> {
    let mut found = Vec::new();
    while let Some(token) = tokens.next() {
        match token.as_str() {
            "(" => found.push(Node::Group(nodes(tokens))),
            ")" => break,
            _ => found.push(Node::Word(token)),
        }
    }
    found
}

/// The names of `WITH name AS (SELECT ...)`: not tables.
fn named_queries(nodes: &[Node], names: &mut Vec<String>) {
    for (at, node) in nodes.iter().enumerate() {
        let Node::Group(inside) = node else {
            continue;
        };
        named_queries(inside, names);
        let mut before = at;
        while before > 0 && ["not", "materialized"].contains(&word(nodes, before - 1)) {
            before -= 1;
        }
        if node.is_query() && before > 1 && word(nodes, before - 1) == "as" {
            let columns = matches!(nodes[before - 2], Node::Group(_));
            if let Some(name) = (before - 2).checked_sub(usize::from(columns)) {
                names.push(word(nodes, name).to_owned());
            }
        }
    }
}

/// [`unscoped`] for what is between two parentheses, each side of a UNION on its own.
fn in_queries(nodes: &[Node], ctes: &[String]) -> Option<String> {
    nodes
        .split(|node| ["union", "intersect", "except"].contains(&node.word()))
        .find_map(|query| in_query(query, ctes))
        .or_else(|| {
            nodes.iter().find_map(|node| match node {
                Node::Group(inside) => in_queries(inside, ctes),
                Node::Word(_) => None,
            })
        })
}

fn in_query(nodes: &[Node], ctes: &[String]) -> Option<String> {
    let ownership = |name: &str| {
        (!ctes.iter().any(|cte| cte == name))
            .then(|| ownership(name))
            .flatten()
    };
    let conflict = (0..nodes.len())
        .find(|&at| word(nodes, at) == "on" && word(nodes, at + 1) == "conflict")
        .unwrap_or(nodes.len());
    let (nodes, conflict) = nodes.split_at(conflict);

    // What the query reads or changes, the name each has in it, and the `ON` of its LEFT JOIN: that one
    // says nothing of the other tables.
    let mut sources: Vec<(&str, &str, Option<&[Node]>)> = Vec::new();
    let mut conditions: Vec<&[Node]> = Vec::new();
    let mut inserted = None;
    let mut in_from = false;
    let mut join = "";
    for at in 0..nodes.len() {
        let here = word(nodes, at);
        let named = match here {
            "from" | "join" => word(nodes, at.wrapping_sub(1)) != "distinct",
            "update" => true,
            "," => in_from,
            _ => false,
        };
        if named {
            let (table, alias) = source_at(nodes, at + 1);
            sources.push((table, alias, None));
        }
        match here {
            "from" | "join" | "," => in_from |= here != ",",
            "left" | "right" | "full" | "inner" | "cross" => join = here,
            "into" => {
                let (table, _) = source_at(nodes, at + 1);
                let columns = nodes[at + 1..].iter().find(|n| matches!(n, Node::Group(_)));
                inserted = Some((table, columns.is_some_and(names_member_id)));
            }
            "on" | "where" => {
                let condition = &nodes[at + 1..];
                let end = condition.iter().position(|n| ENDS.contains(&n.word()));
                let condition = &condition[..end.unwrap_or(condition.len())];
                match (here, join, sources.last_mut()) {
                    ("on", "left", Some(joined)) => joined.2 = Some(condition),
                    // It keeps the rows that do not match.
                    ("on", "right" | "full", _) => {}
                    _ => conditions.push(condition),
                }
                in_from = here == "on";
                join = "";
            }
            word if ENDS.contains(&word) => in_from = false,
            _ => {}
        }
    }

    let names: Vec<&str> = sources.iter().map(|(_, alias, _)| *alias).collect();
    let filtered = |by: Ownership| conditions.iter().any(|c| filters(c, &names, by));
    let reached = sources.iter().find(|(table, _, joined)| {
        ownership(table)
            .is_some_and(|by| !filtered(by) && !joined.is_some_and(|on| filters(on, &names, by)))
    });
    if let Some((table, _, _)) = reached {
        return Some((*table).to_owned());
    }

    let (table, named) = inserted?;
    let by = ownership(table)?;
    let updates = conflict.iter().position(|node| node.word() == "update");
    let update_filtered = |at: usize| {
        let condition = conflict[at..].split(|n| n.word() == "where").nth(1);
        let condition = condition.and_then(|c| c.split(|n| n.word() == "returning").next());
        condition.is_some_and(|c| filters(c, &[table], by))
    };
    let safe = match by {
        Ownership::Column => {
            named
                && updates.is_none_or(|at| {
                    conflict[..at].iter().any(names_member_id) || update_filtered(at)
                })
        }
        // No column to name: the rows come from a query that keeps one member's.
        Ownership::Parent => filtered(by) && updates.is_none_or(update_filtered),
    };
    (!safe).then(|| table.to_owned())
}

/// The words that end a condition.
const ENDS: [&str; 17] = [
    ",",
    "where",
    "join",
    "left",
    "right",
    "full",
    "inner",
    "cross",
    "natural",
    "group",
    "order",
    "having",
    "limit",
    "window",
    "returning",
    "set",
    "values",
];

/// The table at `at`, and what the query calls it. A sub-query has only its alias.
fn source_at(nodes: &[Node], mut at: usize) -> (&str, &str) {
    // UPDATE OR IGNORE
    if word(nodes, at) == "or" {
        at += 2;
    }
    if word(nodes, at + 1) == "." {
        at += 2;
    }
    let table = word(nodes, at);
    at += 1;
    if word(nodes, at) == "as" {
        at += 1;
    }
    let alias = word(nodes, at);
    let none = alias.is_empty()
        || ENDS.contains(&alias)
        || ["on", "using", "indexed", "not", "default", "select"].contains(&alias);
    (table, if none { table } else { alias })
}

fn names_member_id(node: &Node) -> bool {
    matches!(node, Node::Group(inside) if inside.iter().any(|n| n.word() == "member_id"))
}

/// Whether `condition` keeps the rows of one member, or of none, in a query whose tables are `names`.
fn filters(condition: &[Node], names: &[&str], by: Ownership) -> bool {
    condition.split(|n| n.word() == "or").all(|side| {
        side.split(|n| n.word() == "and").any(|part| match part {
            [Node::Group(inside)] => !part[0].is_query() && filters(inside, names, by),
            _ => {
                word(part, 0) != "not"
                    && (compares_member_id(part, names)
                        || by == Ownership::Parent && in_filtered_query(part))
            }
        })
    })
}

/// `EXISTS (SELECT ...)` or `column IN (SELECT ...)`, each side of its UNION filtered on `member_id`.
fn in_filtered_query(part: &[Node]) -> bool {
    let column = if word(part, 1) == "." { 3 } else { 1 };
    let query = match part {
        [exists, query] if exists.word() == "exists" => query,
        _ if part.len() == column + 2 && word(part, column) == "in" => &part[column + 1],
        _ => return false,
    };
    let Node::Group(inside) = query else {
        return false;
    };
    query.is_query()
        && inside
            .split(|node| ["union", "intersect", "except"].contains(&node.word()))
            .all(is_filtered)
}

/// Whether a `WHERE` or an inner `ON` of this sub-query keeps the rows of one member.
fn is_filtered(query: &[Node]) -> bool {
    let mut names = Vec::new();
    for at in 0..query.len() {
        if ["from", "join", ","].contains(&word(query, at)) {
            names.push(source_at(query, at + 1).1);
        }
    }
    let mut join = "";
    (0..query.len()).any(|at| {
        let here = word(query, at);
        if ["left", "right", "full", "inner", "cross"].contains(&here) {
            join = here;
        }
        if here != "where" && here != "on" {
            return false;
        }
        let outer = here == "on" && ["left", "right", "full"].contains(&join);
        join = "";
        let condition = &query[at + 1..];
        let end = condition.iter().position(|n| ENDS.contains(&n.word()));
        let condition = &condition[..end.unwrap_or(condition.len())];
        !outer && filters(condition, &names, Ownership::Parent)
    })
}

/// `member_id = ?1`, `member_id IN (...)`, `member_id IS NULL`, or `member_id` equal to a column of the
/// query around this one. Equal to a column of the same query, it only joins two tables.
fn compares_member_id(part: &[Node], names: &[&str]) -> bool {
    let column = |at: usize| {
        let qualified = word(part, at + 1) == ".";
        (qualified, if qualified { at + 2 } else { at })
    };
    let (_, left) = column(0);
    let is_member_id = |at: usize| word(part, at) == "member_id";
    // The value a `member_id` is compared to, from `at` to the end of the part.
    let given = |at: usize| match part.get(at) {
        Some(Node::Group(_)) => true,
        Some(Node::Word(value)) => {
            value.starts_with(['?', ':', '@', '$'])
                || value.parse::<i64>().is_ok()
                || column(at).0 && !names.contains(&value.as_str())
        }
        None => false,
    };
    if is_member_id(left) {
        return match (word(part, left + 1), word(part, left + 2)) {
            ("in", _) => true,
            ("is", "null") => part.len() == left + 3,
            ("=", _) => given(left + 2),
            _ => false,
        };
    }
    let Some(equal) = part.iter().position(|n| n.word() == "=") else {
        return false;
    };
    let before = word(part, equal.wrapping_sub(1));
    !["<", ">", "!"].contains(&before) && is_member_id(column(equal + 1).1) && given(0)
}

/// How a row of a table belongs to a member.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ownership {
    /// Its `member_id` says so.
    Column,
    /// It goes with a row that belongs to one (`ON DELETE CASCADE`): a transaction with its account.
    Parent,
}

fn ownership(table: &str) -> Option<Ownership> {
    SCHEMA.with(|schema| {
        let conn = schema.as_ref().ok()?;
        let has_column = conn
            .prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = 'member_id'")
            .and_then(|mut found| found.exists([table]))
            .unwrap_or_default();
        if has_column {
            return Some(Ownership::Column);
        }
        conn.prepare(
            "WITH RECURSIVE owned(name) AS (\
               SELECT t.name FROM sqlite_schema t JOIN pragma_table_info(t.name) c \
               WHERE t.type = 'table' AND c.name = 'member_id' \
               UNION \
               SELECT t.name FROM sqlite_schema t JOIN pragma_foreign_key_list(t.name) f \
               JOIN owned o ON o.name = f.\"table\" WHERE t.type = 'table' AND f.on_delete = 'CASCADE') \
             SELECT 1 FROM owned WHERE name = ?1",
        )
        .and_then(|mut found| found.exists([table]))
        .unwrap_or_default()
        .then_some(Ownership::Parent)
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
