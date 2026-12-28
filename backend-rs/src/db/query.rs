//! `query`, `query_as`, `query_scalar`: a statement, its values, then where it runs.

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

use super::decimal;
use super::engine::{Db, DbHandle, DbTx, on_connection};
use super::error::{Error, Result};
use super::value::{DbBind, DbDecode, DbFromRow, DbRow};

/// A statement whose rows are [`DbRow`]s.
pub fn query(sql: &str) -> DbQuery<'_> {
    DbQuery::new(sql, Ok)
}

/// A statement whose rows are read into `T`: a struct deriving [`DbFromRow`], or a tuple.
pub fn query_as<T: DbFromRow>(sql: &str) -> DbQuery<'_, T> {
    DbQuery::new(sql, |row| T::from_row(&row))
}

/// A statement read for its first column.
pub fn query_scalar<T: DbDecode>(sql: &str) -> DbQuery<'_, T> {
    DbQuery::new(sql, |row| row.try_get(0))
}

#[must_use = "a query does nothing until it is fetched or executed"]
pub struct DbQuery<'q, T = DbRow> {
    sql: &'q str,
    values: Vec<Value>,
    read: fn(DbRow) -> Result<T>,
}

impl<'q, T> DbQuery<'q, T> {
    fn new(sql: &'q str, read: fn(DbRow) -> Result<T>) -> Self {
        Self {
            sql,
            values: Vec::new(),
            read,
        }
    }

    /// The value of the next `?n`, from `?1`.
    pub fn bind(mut self, value: impl DbBind) -> Self {
        self.values.push(value.to_sql());
        self
    }

    pub async fn fetch_all<'e>(self, exec: impl DbExec<'e>) -> Result<Vec<T>> {
        let rows = exec.target().rows(self.sql, self.values).await?;
        rows.into_iter().map(self.read).collect()
    }

    pub async fn fetch_optional<'e>(self, exec: impl DbExec<'e>) -> Result<Option<T>> {
        let rows = exec.target().rows(self.sql, self.values).await?;
        rows.into_iter().next().map(self.read).transpose()
    }

    pub async fn fetch_one<'e>(self, exec: impl DbExec<'e>) -> Result<T> {
        self.fetch_optional(exec).await?.ok_or(Error::RowNotFound)
    }

    /// Returns how many rows changed.
    pub async fn execute<'e>(self, exec: impl DbExec<'e>) -> Result<u64> {
        exec.target().execute(self.sql, self.values).await
    }
}

/// Where a statement can run: `&Db`, `&mut DbTx` or `&mut DbHandle`. A function with one statement
/// takes `impl DbExec<'_>`; one with several takes `&mut DbHandle<'_>`.
pub trait DbExec<'e>: Send {
    fn target(self) -> Target<'e>;
}

pub enum Target<'e> {
    /// Outside a transaction: a read takes a reader, a write waits for the writer.
    Pool(&'e Db),
    /// The connection of an open transaction.
    Transaction(&'e Arc<Mutex<Connection>>),
}

impl<'e> DbExec<'e> for &'e Db {
    fn target(self) -> Target<'e> {
        Target::Pool(self)
    }
}

impl<'e> DbExec<'e> for &'e mut DbTx<'_> {
    fn target(self) -> Target<'e> {
        Target::Transaction(self.connection())
    }
}

impl<'e> DbExec<'e> for &'e mut DbHandle<'_> {
    fn target(self) -> Target<'e> {
        match self {
            DbHandle::Pool(db) => Target::Pool(db),
            DbHandle::Transaction { conn, .. } => Target::Transaction(conn),
        }
    }
}

impl<'e> Target<'e> {
    fn rows(self, sql: &str, values: Vec<Value>) -> BoxFuture<'e, Result<Vec<DbRow>>> {
        let sql = sql.to_owned();
        let read_only = is_read_only(&sql);
        let run = move |conn: &Connection| read_rows(conn, &sql, &values);
        Box::pin(async move {
            match self {
                Self::Transaction(conn) => on_connection(conn, run).await,
                Self::Pool(db) if read_only => db.on_reader(run).await,
                Self::Pool(db) => db.on_writer(run).await,
            }
        })
    }

    fn execute(self, sql: &str, values: Vec<Value>) -> BoxFuture<'e, Result<u64>> {
        let sql = sql.to_owned();
        let run = move |conn: &Connection| execute(conn, &sql, &values);
        Box::pin(async move {
            match self {
                Self::Transaction(conn) => on_connection(conn, run).await,
                Self::Pool(db) => db.on_writer(run).await,
            }
        })
    }
}

fn read_rows(conn: &Connection, sql: &str, values: &[Value]) -> Result<Vec<DbRow>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let columns: Arc<[String]> = stmt.column_names().map(str::to_owned).collect();
    let scales: Vec<Option<u32>> = columns
        .iter()
        .map(|name| decimal::decimal_column_scale(sql, name))
        .collect();
    let mut rows = stmt.query(params_from_iter(values))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let values = scales
            .iter()
            .enumerate()
            .map(|(i, scale)| Ok(pad_decimal(row.get(i)?, *scale)))
            .collect::<Result<_>>()?;
        out.push(DbRow::new(Arc::clone(&columns), values));
    }
    Ok(out)
}

/// Gives the value of a decimal column the column's number of decimals.
fn pad_decimal(value: Value, scale: Option<u32>) -> Value {
    let Some(scale) = scale else { return value };
    let padded = match &value {
        Value::Text(raw) => decimal::format_decimal_scale(raw, scale),
        Value::Integer(n) => decimal::format_decimal_scale(&n.to_string(), scale),
        _ => None,
    };
    padded.map_or(value, Value::Text)
}

fn execute(conn: &Connection, sql: &str, values: &[Value]) -> Result<u64> {
    let mut stmt = conn.prepare_cached(sql)?;
    if stmt.column_count() == 0 {
        return Ok(stmt.execute(params_from_iter(values))? as u64);
    }
    // A statement with RETURNING writes its rows as they are read.
    let mut rows = stmt.query(params_from_iter(values))?;
    while rows.next()?.is_some() {}
    Ok(conn.changes())
}

/// Whether `sql` can run on a read-only connection. When in doubt it says no, and the query goes to
/// the writer, where everything works: a `WITH` that names a write keyword anywhere is one.
fn is_read_only(sql: &str) -> bool {
    let mut words = sql
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty());
    let is = |word: &str, list: &[&str]| list.iter().any(|w| word.eq_ignore_ascii_case(w));
    match words.next() {
        Some(first) if is(first, &["SELECT", "VALUES", "EXPLAIN"]) => true,
        Some(first) if is(first, &["WITH"]) => {
            !words.any(|word| is(word, &["INSERT", "UPDATE", "DELETE", "REPLACE"]))
        }
        _ => false,
    }
}

/// Placeholders for a `VALUES` clause of several rows: `(?1,?2),(?3,?4)`.
pub(crate) fn values_list(rows: usize, columns: usize) -> String {
    let row = |r: usize| {
        let numbers: Vec<String> = (1..=columns)
            .map(|c| format!("?{}", r * columns + c))
            .collect();
        format!("({})", numbers.join(","))
    };
    (0..rows).map(row).collect::<Vec<_>>().join(",")
}
