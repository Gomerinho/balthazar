//! The one way to read a decimal from a text or from a JSON value.
//!
//! What a file or a page adds around the number (a decimal comma, spaces between thousands, a currency or
//! percent sign) is taken off by the reader of that format, which then calls [`from_text`]. A reader of an
//! API takes nothing off: such a text is not a number there.

use rust_decimal::Decimal;
use serde_json::Value;

/// A sign, digits with at most one point, an exponent. None for anything else, a blank or a space around
/// it included, and for a number too large for a `Decimal`.
///
/// The scale is the one written (`1.50` keeps two decimals). Decimals past the 28 or 29 digits a `Decimal`
/// holds are rounded half up, with an exponent or without.
pub fn from_text(text: &str) -> Option<Decimal> {
    // rust_decimal reads `1_000` and `1e-+3`.
    if text.contains('_') || text.contains("-+") {
        return None;
    }
    text.parse().ok()
}

/// A JSON number, with the digits it was written with. None for anything else, a text included.
pub fn from_json_number(value: &Value) -> Option<Decimal> {
    match value {
        Value::Number(number) => from_text(&number.to_string()),
        _ => None,
    }
}

/// A JSON number, or a text that holds one. None for anything else: null and a blank text are not zero.
pub fn from_json(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(text) => from_text(text.trim()),
        value => from_json_number(value),
    }
}

/// The field holds something, and it is not a number.
#[derive(Debug, PartialEq, Eq)]
pub struct NotANumber;

/// [`from_json`] for a field that may be left out: absent, null or blank is `Ok(None)`.
pub fn from_optional_json(value: Option<&Value>) -> Result<Option<Decimal>, NotANumber> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(value) => from_json(value).map(Some).ok_or(NotANumber),
    }
}
