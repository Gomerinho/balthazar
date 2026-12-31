//! What the code reads of Trade Republic's cash and portfolio answers. A figure that is not there, or
//! that is not a number, says so instead of becoming zero.

use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

/// An amount, a price or a number of shares: a number, its text, or either under `value`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Figure {
    /// No such field, null or blank.
    #[default]
    Absent,
    Unreadable,
    Read(Decimal),
}

impl Figure {
    fn of(node: &Value) -> Self {
        let text = match node {
            Value::Null => return Self::Absent,
            Value::Object(fields) => return fields.get("value").map_or(Self::Absent, Self::of),
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.clone(),
            Value::Bool(_) | Value::Array(_) => return Self::Unreadable,
        };
        if text.trim().is_empty() {
            return Self::Absent;
        }
        big_decimal(&text).map_or(Self::Unreadable, Self::Read)
    }

    /// `Err` for a figure that is there and is not a number.
    pub fn optional(self, field: &'static str) -> Result<Option<Decimal>, &'static str> {
        match self {
            Self::Absent => Ok(None),
            Self::Unreadable => Err(field),
            Self::Read(value) => Ok(Some(value)),
        }
    }
}

impl<'de> Deserialize<'de> for Figure {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(|node| Self::of(&node))
    }
}

/// new BigDecimal(text): plain or scientific notation, no surrounding whitespace.
pub fn big_decimal(text: &str) -> Option<Decimal> {
    if text.is_empty() || text.trim() != text {
        return None;
    }
    Decimal::from_str_exact(text)
        .or_else(|_| Decimal::from_str(text))
        .or_else(|_| Decimal::from_scientific(text))
        .ok()
}

/// One pocket of an `availableCash` answer, under either name its figure has had.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Pocket {
    #[serde(deserialize_with = "account_number")]
    account_number: Option<String>,
    value: Figure,
    amount: Figure,
}

/// The number as text, whether Trade Republic quotes it or not; None for a blank one.
fn account_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(text) => Some(text).filter(|t| !t.trim().is_empty()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

/// The cash of an `availableCash` answer: zero when it lists none, `Err` (what is wrong with it)
/// when a figure is missing or cannot be read, `Ok(None)` when it was read and does not say how much
/// cash there is. The caller leaves the stored balance as it is for both.
///
/// With `account_number`, only that pocket is read when the answer numbers them, so an unscoped
/// answer can never leak another account's balance or count it twice.
pub fn cash(json: &str, account_number: Option<&str>) -> Result<Option<Decimal>, &'static str> {
    let root: Value = serde_json::from_str(json).map_err(|_| "not JSON")?;
    let pockets = match root.get("availableCash").unwrap_or(&root) {
        Value::Array(items) => items.iter().map(pocket).collect::<Result<Vec<_>, _>>()?,
        target @ Value::Object(_) => vec![pocket(target)?],
        _ => return Err("no list of pockets"),
    };
    if pockets.is_empty() {
        return Ok(Some(Decimal::ZERO));
    }
    let numbered = pockets.iter().any(|p| p.account_number.is_some());
    let wanted = account_number.filter(|_| numbered);
    let figures = pockets
        .iter()
        .filter(|p| wanted.is_none() || p.account_number.as_deref() == wanted)
        .map(|pocket| {
            let figure = match pocket.value {
                Figure::Absent => pocket.amount,
                value => value,
            };
            figure.optional("unreadable `amount`")?.ok_or("no `amount`")
        })
        .collect::<Result<Vec<_>, _>>()?;
    // An overdraft, when there is only one figure to choose from.
    if let [only] = figures[..] {
        return Ok(Some(only));
    }
    let cash = figures.into_iter().find(|value| *value >= Decimal::ZERO);
    if cash.is_none() {
        tracing::warn!(
            "TR availableCash: only negative pockets, or none with the number asked for"
        );
    }
    Ok(cash)
}

fn pocket(node: &Value) -> Result<Pocket, &'static str> {
    if node.is_number() {
        return Ok(Pocket {
            value: Figure::of(node),
            ..Pocket::default()
        });
    }
    Pocket::deserialize(node).map_err(|_| "a pocket is not an object")
}

#[derive(Deserialize)]
struct Portfolio {
    categories: Option<Vec<Map<String, Value>>>,
    positions: Option<Vec<PositionAnswer>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Category {
    category_type: Option<String>,
    #[serde(default)]
    positions: Vec<PositionAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PositionAnswer {
    isin: Option<String>,
    /// The name of `isin` in the older answers.
    instrument_id: Option<String>,
    instrument_type: Option<String>,
    #[serde(default)]
    net_size: Figure,
    #[serde(default)]
    average_buy_in: Figure,
}

/// A position that says which instrument it is and how much of it is held.
#[derive(Debug, Clone)]
pub struct Position {
    pub isin: String,
    /// Empty when Trade Republic does not class the position.
    pub category_type: String,
    pub instrument_type: String,
    /// Never `Absent`.
    pub net_size: Figure,
    pub average_buy_in: Figure,
}

/// The positions of a `compactPortfolioByType` answer, `Err` (what is wrong with it) when one cannot
/// be told: without it the total would be short, and its line deleted.
pub fn positions(json: &str) -> Result<Vec<Position>, &'static str> {
    const SHAPE: &str = "not the JSON expected";
    let mut found = Vec::new();
    if json.trim_start().starts_with('[') {
        let list = serde_json::from_str(json).map_err(|_| SHAPE)?;
        add_positions(&mut found, "", list)?;
        return Ok(found);
    }
    let root: Portfolio = serde_json::from_str(json).map_err(|_| SHAPE)?;
    let Some(categories) = root.categories else {
        let list = root.positions.ok_or("no `categories`")?;
        add_positions(&mut found, "", list)?;
        return Ok(found);
    };
    // One category may leave its list out when empty; all of them is another name for the list, and so
    // is a list under another name.
    let unlisted = |c: &Map<String, Value>| c.get("positions").is_none_or(Value::is_null);
    if !categories.is_empty() && categories.iter().all(unlisted) {
        return Err("no `positions` in any category");
    }
    for fields in categories {
        if unlisted(&fields) {
            if fields.values().any(Value::is_array) {
                return Err("a category with another list than `positions`");
            }
            tracing::warn!("TR compactPortfolioByType: a category without `positions`");
            continue;
        }
        let category: Category = serde_json::from_value(fields.into()).map_err(|_| SHAPE)?;
        let category_type = category.category_type.unwrap_or_default();
        add_positions(&mut found, &category_type, category.positions)?;
    }
    Ok(found)
}

fn add_positions(
    found: &mut Vec<Position>,
    category_type: &str,
    list: Vec<PositionAnswer>,
) -> Result<(), &'static str> {
    for answer in list {
        // Nothing is held: what else it leaves out does not matter.
        if answer.net_size == Figure::Read(Decimal::ZERO) {
            continue;
        }
        if answer.net_size == Figure::Absent {
            return Err("no `netSize` on a position");
        }
        let isin = answer
            .isin
            .or(answer.instrument_id)
            .filter(|isin| !isin.is_empty())
            .ok_or("no `isin` on a position")?;
        found.push(Position {
            isin,
            category_type: category_type.to_owned(),
            instrument_type: answer.instrument_type.unwrap_or_default(),
            net_size: answer.net_size,
            average_buy_in: answer.average_buy_in,
        });
    }
    Ok(())
}
