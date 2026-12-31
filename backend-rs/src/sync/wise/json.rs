//! WiseJson: the profile list and balance list responses.

use std::str::FromStr;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Map, Number, Value};

use super::WiseJar;
use crate::ledger::sync_error::{SyncError, SyncErrorKind};
use crate::ledger::sync_values::{java_is_blank, java_trim};

const UNREADABLE: &str = "Wise returned a response Picsou could not read.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Profile {
    pub id: i64,
    pub business: bool,
}

pub(super) fn profiles(json: &str) -> Result<Vec<Profile>, SyncError> {
    Ok(array(json)?
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|node| {
            let id = node.get("id").and_then(as_long)?;
            let business = text(node, "type").is_some_and(|t| t.eq_ignore_ascii_case("BUSINESS"));
            Some(Profile { id, business })
        })
        .collect())
}

/// Jars only. A row without an id, a currency or a readable amount is skipped.
pub(super) fn jars(json: &str, profile: Profile) -> Result<Vec<WiseJar>, SyncError> {
    Ok(array(json)?
        .iter()
        .filter_map(Value::as_object)
        .filter(|node| text(node, "type").is_some_and(|t| t.eq_ignore_ascii_case("SAVINGS")))
        .filter_map(|node| {
            let total_worth =
                amount(node.get("totalWorth")).or_else(|| amount(node.get("amount")))?;
            let balance_id = node.get("id").and_then(as_long)?;
            let currency = text(node, "currency")?;
            Some(WiseJar {
                balance_id,
                business: profile.business,
                name: text(node, "name"),
                currency: currency.to_uppercase(),
                total_worth,
            })
        })
        .collect())
}

/// The first JSON value of the body, as Jackson's readTree reads it (trailing content ignored).
/// The parser's message is never kept: it quotes the body, which is account data.
fn array(json: &str) -> Result<Vec<Value>, SyncError> {
    match serde_json::Deserializer::from_str(json)
        .into_iter::<Value>()
        .next()
    {
        Some(Ok(Value::Array(items))) => Ok(items),
        _ => Err(SyncError::uncoded(UNREADABLE).kind(SyncErrorKind::FormatChanged)),
    }
}

fn amount(money: Option<&Value>) -> Option<Decimal> {
    match money?.as_object()?.get("value")? {
        Value::Number(n) => decimal(n),
        _ => None,
    }
}

fn decimal(n: &Number) -> Option<Decimal> {
    let text = n.to_string();
    Decimal::from_str(&text)
        .or_else(|_| Decimal::from_scientific(&text))
        .ok()
}

/// JsonNode.canConvertToLong then asLong: an integral number in range, or a fractional one in
/// range truncated.
fn as_long(value: &Value) -> Option<i64> {
    let Value::Number(n) = value else {
        return None;
    };
    n.as_i64().or_else(|| decimal(n)?.trunc().to_i64())
}

fn text(node: &Map<String, Value>, field: &str) -> Option<String> {
    match node.get(field) {
        Some(Value::String(s)) if !java_is_blank(s) => Some(java_trim(s).to_owned()),
        _ => None,
    }
}
