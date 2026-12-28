//! Query parameter bindings (`DbArgs` and `DbBind`).
//!
//! Each `.bind(val)` call encodes into a `Vec<rusqlite::types::Value>` buffer (exact canonical `TEXT` for `Decimal`, RFC 3339
//! UTC for timestamps, ISO-8601 for dates, JSON arrays for `= ANY($n)` / `!= ALL($n)`).

use std::borrow::Cow;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use rusqlite::types::Value as SqliteValue;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::db::sqlite::decimal;

/// Argument buffer built incrementally by `.bind(...)`.
#[derive(Default)]
pub struct DbArgs {
    sqlite: Vec<SqliteValue>,
}

impl DbArgs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push<T: DbBind>(&mut self, value: T) {
        self.sqlite.push(value.to_sqlite_value());
    }

    pub(crate) fn into_sqlite(self) -> Vec<SqliteValue> {
        self.sqlite
    }
}

/// Trait implemented by every Rust value that can be bound into a query.
pub trait DbBind: Sized {
    /// Encodes `self` into a canonical `rusqlite::types::Value`.
    fn to_sqlite_value(&self) -> SqliteValue;
}

impl<T: DbBind> DbBind for Option<T> {
    fn to_sqlite_value(&self) -> SqliteValue {
        match self {
            Some(v) => v.to_sqlite_value(),
            None => SqliteValue::Null,
        }
    }
}

impl<'a, T> DbBind for &'a Option<T>
where
    &'a T: DbBind,
{
    fn to_sqlite_value(&self) -> SqliteValue {
        match self {
            Some(v) => v.to_sqlite_value(),
            None => SqliteValue::Null,
        }
    }
}

macro_rules! impl_copy_int_bind {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl DbBind for $ty {

                fn to_sqlite_value(&self) -> SqliteValue {
                    SqliteValue::Integer(i64::from(*self))
                }
            }

            impl DbBind for &$ty {

                fn to_sqlite_value(&self) -> SqliteValue {
                    SqliteValue::Integer(i64::from(**self))
                }
            }
        )+
    };
}

impl_copy_int_bind!(i16, i32, i64);

impl DbBind for bool {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Integer(i64::from(*self))
    }
}

impl DbBind for &bool {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Integer(i64::from(**self))
    }
}

impl DbBind for String {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.clone())
    }
}

impl DbBind for &String {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text((*self).clone())
    }
}

impl DbBind for &str {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text((*self).to_owned())
    }
}

impl DbBind for Cow<'_, str> {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.as_ref().to_owned())
    }
}

impl DbBind for Decimal {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(decimal::to_sqlite_text(*self))
    }
}

impl DbBind for &Decimal {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(decimal::to_sqlite_text(**self))
    }
}

impl DbBind for NaiveDate {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.format("%Y-%m-%d").to_string())
    }
}

impl DbBind for &NaiveDate {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.format("%Y-%m-%d").to_string())
    }
}

impl DbBind for NaiveDateTime {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string())
    }
}

impl DbBind for &NaiveDateTime {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string())
    }
}

impl DbBind for DateTime<Utc> {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.to_rfc3339_opts(SecondsFormat::Micros, true))
    }
}

impl DbBind for &DateTime<Utc> {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.to_rfc3339_opts(SecondsFormat::Micros, true))
    }
}

impl DbBind for Uuid {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.hyphenated().to_string())
    }
}

impl DbBind for &Uuid {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.hyphenated().to_string())
    }
}

impl DbBind for Vec<u8> {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Blob(self.clone())
    }
}

impl DbBind for &Vec<u8> {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Blob((*self).clone())
    }
}

impl DbBind for &[u8] {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Blob(self.to_vec())
    }
}

impl DbBind for serde_json::Value {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text(self.to_string())
    }
}

impl DbBind for &serde_json::Value {
    fn to_sqlite_value(&self) -> SqliteValue {
        SqliteValue::Text((*self).to_string())
    }
}

// Array bindings (`= ANY($n)` / `!= ALL($n)`):
// encoded as JSON arrays consumed by `json_each(?n)`.

fn to_json_array<T: serde::Serialize>(slice: &[T]) -> SqliteValue {
    SqliteValue::Text(serde_json::to_string(slice).unwrap_or_else(|_| "[]".to_owned()))
}

impl DbBind for Vec<i64> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &Vec<i64> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &[i64] {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for Vec<i32> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &Vec<i32> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &[i32] {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for Vec<String> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &Vec<String> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &[String] {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for &[&str] {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self)
    }
}

impl DbBind for Vec<&str> {
    fn to_sqlite_value(&self) -> SqliteValue {
        to_json_array(self.as_slice())
    }
}
