//! The SQL functions SQLite lacks, registered on every connection: `now()`, `least`, `greatest`, and a
//! `lower` and `upper` that know accents. The `dec_*` ones are in `decimal.rs`.

use crate::read_decimal;

use chrono::{SecondsFormat, Utc};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value as SqliteValue;
use rust_decimal::Decimal;

/// The functions the queries and the migrations call. A new one goes in `macros/src/sql.rs` too.
pub(super) fn register(conn: &Connection) -> rusqlite::Result<()> {
    super::decimal::register_decimal_functions(conn)?;
    register_now(conn)?;
    register_extrema(conn)?;
    register_unicode_case(conn)
}

/// Registers the `now()` SQLite scalar UDF returning an RFC 3339 UTC microsecond timestamp string.
#[expect(
    clippy::disallowed_methods,
    reason = "application SQL binds the app clock: this only serves a migration's `DEFAULT now()` and writes outside the application"
)]
fn register_now(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS;
    conn.create_scalar_function("now", 0, flags, |_ctx| {
        Ok(Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true))
    })
}

/// Registers `least(...)` and `greatest(...)`. Unlike SQLite's own `min(a, b)` and `max(a, b)`, they
/// skip NULL arguments (NULL only when all are) and compare decimals stored as text by value.
fn register_extrema(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_INNOCUOUS
        | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("least", -1, flags, |ctx| eval_extrema(ctx, true))?;
    conn.create_scalar_function("greatest", -1, flags, |ctx| eval_extrema(ctx, false))?;
    Ok(())
}

fn eval_extrema(
    ctx: &rusqlite::functions::Context<'_>,
    pick_min: bool,
) -> rusqlite::Result<SqliteValue> {
    let mut best: Option<SqliteValue> = None;
    for i in 0..ctx.len() {
        let val = ctx.get::<SqliteValue>(i)?;
        if matches!(val, SqliteValue::Null) {
            continue;
        }
        best = match best {
            None => Some(val),
            Some(current) => {
                let ord = compare_values(&val, &current);
                let replace = if pick_min { ord.is_lt() } else { ord.is_gt() };
                Some(if replace { val } else { current })
            }
        };
    }
    Ok(best.unwrap_or(SqliteValue::Null))
}

fn compare_values(a: &SqliteValue, b: &SqliteValue) -> std::cmp::Ordering {
    match (a, b) {
        (SqliteValue::Integer(x), SqliteValue::Integer(y)) => x.cmp(y),
        (SqliteValue::Text(x), SqliteValue::Text(y)) => {
            if let (Some(dx), Some(dy)) = (read_decimal::from_text(x), read_decimal::from_text(y)) {
                dx.cmp(&dy)
            } else {
                x.cmp(y)
            }
        }
        (SqliteValue::Integer(x), SqliteValue::Text(y)) => {
            if let Some(dy) = read_decimal::from_text(y) {
                Decimal::from(*x).cmp(&dy)
            } else {
                x.to_string().cmp(y)
            }
        }
        (SqliteValue::Text(x), SqliteValue::Integer(y)) => {
            if let Some(dx) = read_decimal::from_text(x) {
                dx.cmp(&Decimal::from(*y))
            } else {
                x.cmp(&y.to_string())
            }
        }
        (SqliteValue::Real(x), SqliteValue::Real(y)) => x.total_cmp(y),
        (SqliteValue::Integer(x), SqliteValue::Real(y)) => {
            Decimal::try_from(*y).map_or(std::cmp::Ordering::Equal, |dy| Decimal::from(*x).cmp(&dy))
        }
        (SqliteValue::Real(x), SqliteValue::Integer(y)) => {
            Decimal::try_from(*x).map_or(std::cmp::Ordering::Equal, |dx| dx.cmp(&Decimal::from(*y)))
        }
        (SqliteValue::Blob(x), SqliteValue::Blob(y)) => x.cmp(y),
        _ => std::cmp::Ordering::Equal,
    }
}

/// Overrides SQLite's ASCII-only built-in `lower(x)` and `upper(x)` with Unicode-aware
/// equivalents, so expression unique indexes (`lower(name)`, `lower(label)`) and queries fold
/// accented letters too.
fn register_unicode_case(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_INNOCUOUS
        | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("lower", 1, flags, |ctx| eval_unicode_case(ctx, false))?;
    conn.create_scalar_function("upper", 1, flags, |ctx| eval_unicode_case(ctx, true))?;
    Ok(())
}

fn eval_unicode_case(
    ctx: &rusqlite::functions::Context<'_>,
    to_upper: bool,
) -> rusqlite::Result<SqliteValue> {
    let text = match ctx.get::<SqliteValue>(0)? {
        SqliteValue::Null => return Ok(SqliteValue::Null),
        SqliteValue::Text(s) => s,
        SqliteValue::Integer(n) => n.to_string(),
        SqliteValue::Real(f) => f.to_string(),
        SqliteValue::Blob(b) => String::from_utf8_lossy(&b).into_owned(),
    };
    Ok(SqliteValue::Text(if to_upper {
        text.to_uppercase()
    } else {
        text.to_lowercase()
    }))
}
