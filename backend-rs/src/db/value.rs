//! How a Rust value is stored in SQLite and read back.
//!
//! `rusqlite` has `ToSql` and `FromSql`, but not for `Decimal`, and its text for a timestamp is not the
//! one the databases already hold. An amount is exact text, a timestamp RFC 3339 in UTC with
//! microseconds, a list a JSON array for `IN (SELECT value FROM json_each(?n))`.

use std::borrow::Cow;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use rusqlite::types::Value;
use rust_decimal::Decimal;
use uuid::Uuid;

use super::decimal::{self, DecimalCodecError};
use super::error::{Error, Result};

/// A value `.bind()` takes.
pub trait DbBind {
    fn to_sql(&self) -> Value;
}

impl<T: DbBind + ?Sized> DbBind for &T {
    fn to_sql(&self) -> Value {
        (**self).to_sql()
    }
}

impl<T: DbBind> DbBind for Option<T> {
    fn to_sql(&self) -> Value {
        self.as_ref().map_or(Value::Null, DbBind::to_sql)
    }
}

macro_rules! bind {
    ($($ty:ty: $value:ident => $sql:expr;)+) => {
        $(impl DbBind for $ty {
            fn to_sql(&self) -> Value {
                let $value = self;
                $sql
            }
        })+
    };
}

bind! {
    i16: v => Value::Integer(i64::from(*v));
    i32: v => Value::Integer(i64::from(*v));
    i64: v => Value::Integer(*v);
    bool: v => Value::Integer(i64::from(*v));
    str: v => Value::Text(v.to_owned());
    String: v => Value::Text(v.clone());
    Cow<'_, str>: v => Value::Text(v.to_string());
    Decimal: v => Value::Text(decimal::to_sqlite_text(*v));
    NaiveDate: v => Value::Text(v.format("%Y-%m-%d").to_string());
    NaiveDateTime: v => v.and_utc().to_sql();
    DateTime<Utc>: v => Value::Text(v.to_rfc3339_opts(SecondsFormat::Micros, true));
    Uuid: v => Value::Text(v.hyphenated().to_string());
    serde_json::Value: v => Value::Text(v.to_string());
    [u8]: v => Value::Blob(v.to_vec());
    Vec<u8>: v => Value::Blob(v.clone());
    [i32]: v => json_array(v);
    [i64]: v => json_array(v);
    [String]: v => json_array(v);
    [&str]: v => json_array(v);
    Vec<i32>: v => json_array(v);
    Vec<i64>: v => json_array(v);
    Vec<String>: v => json_array(v);
    Vec<&str>: v => json_array(v);
}

fn json_array<T: serde::Serialize>(items: &[T]) -> Value {
    Value::Text(serde_json::to_string(items).unwrap_or_else(|_| "[]".to_owned()))
}

/// A value a column can be read into.
pub trait DbDecode: Sized {
    fn from_sql(value: &Value) -> Result<Self>;
}

impl<T: DbDecode> DbDecode for Option<T> {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            Value::Null => Ok(None),
            other => T::from_sql(other).map(Some),
        }
    }
}

fn decode_error(message: String) -> Error {
    Error::Decode(message.into())
}

/// Names the type found, not the value: errors are logged, and a value can be an amount.
fn mismatch<T>(found: &Value) -> Error {
    decode_error(format!(
        "expected {}, found {}",
        std::any::type_name::<T>(),
        found.data_type()
    ))
}

fn text<T>(value: &Value) -> Result<&str> {
    match value {
        Value::Text(raw) => Ok(raw),
        other => Err(mismatch::<T>(other)),
    }
}

impl DbDecode for i64 {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            Value::Integer(n) => Ok(*n),
            other => Err(mismatch::<Self>(other)),
        }
    }
}

impl DbDecode for i32 {
    fn from_sql(value: &Value) -> Result<Self> {
        Self::try_from(i64::from_sql(value)?).map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for i16 {
    fn from_sql(value: &Value) -> Result<Self> {
        Self::try_from(i64::from_sql(value)?).map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for bool {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            Value::Integer(0) => Ok(false),
            Value::Integer(1) => Ok(true),
            other => Err(mismatch::<Self>(other)),
        }
    }
}

impl DbDecode for String {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            // An integer column read as text.
            Value::Integer(n) => Ok(n.to_string()),
            other => text::<Self>(other).map(str::to_owned),
        }
    }
}

impl DbDecode for Decimal {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            Value::Text(raw) => decimal::from_sqlite_text(raw).map_err(|e| Error::Decode(e.into())),
            // An exact integer from SQL, like `COALESCE(dec_sum(amount), 0)`.
            Value::Integer(n) => Ok(Self::from(*n)),
            Value::Real(_) => Err(Error::Decode(DecimalCodecError::FloatValueForbidden.into())),
            other => Err(mismatch::<Self>(other)),
        }
    }
}

impl DbDecode for NaiveDateTime {
    fn from_sql(value: &Value) -> Result<Self> {
        let raw = text::<Self>(value)?.trim();
        if let Ok(at) = DateTime::parse_from_rfc3339(raw) {
            // allowed(local-day): this reads back a date-time stored in UTC, and keeps its time
            return Ok(at.naive_utc());
        }
        Self::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f")
            .or_else(|_| Self::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f"))
            .map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for DateTime<Utc> {
    fn from_sql(value: &Value) -> Result<Self> {
        NaiveDateTime::from_sql(value).map(|at| at.and_utc())
    }
}

impl DbDecode for NaiveDate {
    fn from_sql(value: &Value) -> Result<Self> {
        Self::parse_from_str(text::<Self>(value)?.trim(), "%Y-%m-%d")
            .map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for Uuid {
    fn from_sql(value: &Value) -> Result<Self> {
        Self::parse_str(text::<Self>(value)?.trim()).map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for serde_json::Value {
    fn from_sql(value: &Value) -> Result<Self> {
        serde_json::from_str(text::<Self>(value)?).map_err(|e| Error::Decode(e.into()))
    }
}

impl DbDecode for Vec<u8> {
    fn from_sql(value: &Value) -> Result<Self> {
        match value {
            Value::Blob(bytes) => Ok(bytes.clone()),
            other => Err(mismatch::<Self>(other)),
        }
    }
}

/// One row of a result, out of the connection it came from.
#[derive(Debug)]
pub struct DbRow {
    columns: Arc<[String]>,
    values: Vec<Value>,
}

impl DbRow {
    pub(super) fn new(columns: Arc<[String]>, values: Vec<Value>) -> Self {
        Self { columns, values }
    }

    /// The column at this position, from 0.
    pub fn try_get<T: DbDecode>(&self, position: usize) -> Result<T> {
        let value = self
            .values
            .get(position)
            .ok_or_else(|| Error::ColumnNotFound(position.to_string()))?;
        T::from_sql(value).map_err(|error| match error {
            Error::Decode(source) => Error::Column {
                column: self.columns[position].clone(),
                source,
            },
            other => other,
        })
    }

    /// The column of this name.
    pub fn named<T: DbDecode>(&self, name: &str) -> Result<T> {
        let position = self
            .columns
            .iter()
            .position(|column| column.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error::ColumnNotFound(name.to_owned()))?;
        self.try_get(position)
    }
}

/// A row read into a struct (`#[derive(DbFromRow)]`, by column name) or a tuple (by position).
pub trait DbFromRow: Sized {
    fn from_row(row: &DbRow) -> Result<Self>;
}

macro_rules! tuple_from_row {
    ($($column:tt $ty:ident),+) => {
        impl<$($ty: DbDecode),+> DbFromRow for ($($ty,)+) {
            fn from_row(row: &DbRow) -> Result<Self> {
                Ok(($(row.try_get::<$ty>($column)?,)+))
            }
        }
    };
}

tuple_from_row!(0 A);
tuple_from_row!(0 A, 1 B);
tuple_from_row!(0 A, 1 B, 2 C);
tuple_from_row!(0 A, 1 B, 2 C, 3 D);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J, 10 K);
tuple_from_row!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J, 10 K, 11 L);

/// A text that is not one of an enum's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value {value:?}")]
pub struct UnknownVariant {
    pub kind: &'static str,
    pub value: String,
}

/// An enum stored and serialized as text, with `as_str` and `FromStr`.
macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, ::serde::Serialize, ::serde::Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            #[allow(dead_code, reason = "not every enum has its values listed")]
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::db::UnknownVariant;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($text => Ok($name::$variant),)+
                    _ => Err($crate::db::UnknownVariant { kind: stringify!($name), value: value.to_owned() }),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl $crate::db::DbBind for $name {
            fn to_sql(&self) -> ::rusqlite::types::Value {
                self.as_str().to_sql()
            }
        }

        impl $crate::db::DbDecode for $name {
            fn from_sql(value: &::rusqlite::types::Value) -> $crate::db::Result<Self> {
                let text = <String as $crate::db::DbDecode>::from_sql(value)?;
                text.parse().map_err(|e: $crate::db::UnknownVariant| $crate::db::Error::Decode(e.into()))
            }
        }
    };
}
pub(crate) use string_enum;
