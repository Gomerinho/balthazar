//! What a provider answered, decoded: the one place that tells a network failure, a rate limit, a
//! refusal and an answer of another shape apart. The market providers and the AI ones read their
//! JSON here.
//!
//! The struct an answer is read into says what the code needs. A plain field is required, a field
//! read with [`nullable`] must be there but may be null, and an `Option` may be left out.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::num::json_double;
use super::yahoo::{safe, transport_message};
use crate::http::body::{ReadBodyError, read_capped_bytes};
use crate::read_decimal;

/// Why a provider gave nothing usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnswerError {
    #[error("{0}")]
    Network(String),
    #[error("HTTP {status}")]
    RateLimited {
        status: u16,
        retry_after: Option<String>,
    },
    #[error("HTTP {0}")]
    Http(u16),
    /// An error inside an HTTP 200, by its code: the provider's own words may quote the request.
    #[error("refused ({0})")]
    Refused(String),
    /// Where the answer is not what this code reads. Already logged.
    #[error("unexpected answer")]
    Shape(String),
}

/// Logs that `provider` answers in another shape, and where, never what it answered.
pub fn unexpected(provider: &'static str, place: &str) -> AnswerError {
    let place: String = safe(place).chars().take(160).collect();
    tracing::warn!("{provider} answered in an unexpected shape, at {place}");
    AnswerError::Shape(place)
}

/// The response when it is a success, else why it is not.
pub fn check(response: reqwest::Response) -> Result<reqwest::Response, AnswerError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(match status.as_u16() {
        // 529 is Anthropic's "overloaded".
        status @ (429 | 529) => AnswerError::RateLimited {
            status,
            retry_after: response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        },
        status => AnswerError::Http(status),
    })
}

/// The decoded body of a successful response of at most `max_bytes`.
pub async fn read<T: DeserializeOwned>(
    provider: &'static str,
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<T, AnswerError> {
    match read_capped_bytes(check(response)?, max_bytes).await {
        Ok(body) => decode(provider, &body),
        Err(ReadBodyError::Transport(e)) => Err(AnswerError::Network(transport_message(&e))),
        Err(ReadBodyError::TooLarge { limit }) => {
            Err(unexpected(provider, &format!(".: more than {limit} bytes")))
        }
    }
}

/// `body` as a `T`. One that is not a `T` is a refusal when it carries an error, else another shape.
pub fn decode<T: DeserializeOwned>(provider: &'static str, body: &[u8]) -> Result<T, AnswerError> {
    let mut json = serde_json::Deserializer::from_slice(body);
    let place = match serde_path_to_error::deserialize(&mut json) {
        Ok(value) if json.end().is_ok() => return Ok(value),
        Ok(_) => ".: not JSON".to_owned(),
        Err(e) => place_of(&e),
    };
    let refused = serde_json::from_slice(body).ok().as_ref().and_then(refusal);
    Err(refused.unwrap_or_else(|| unexpected(provider, &place)))
}

/// `decode`, for a body already parsed.
pub fn decode_value<T: DeserializeOwned>(
    provider: &'static str,
    body: Value,
) -> Result<T, AnswerError> {
    if let Some(refused) = refusal(&body) {
        return Err(refused);
    }
    serde_path_to_error::deserialize(body).map_err(|e| unexpected(provider, &place_of(&e)))
}

/// Decodes one JSON value at the start of `text`, stopping right after it (for JSON embedded in
/// HTML). Any decoding error is logged under `provider` prefixed with `axis` and returned as
/// [`AnswerError::Shape`].
pub fn decode_embedded<T: DeserializeOwned>(
    provider: &'static str,
    axis: &str,
    text: &str,
) -> Result<T, AnswerError> {
    let mut json = serde_json::Deserializer::from_str(text);
    serde_path_to_error::deserialize(&mut json).map_err(|e| {
        let place = place_of(&e);
        let detail = place.strip_prefix(".: ").unwrap_or(&place);
        unexpected(provider, &format!("{axis}: {detail}"))
    })
}

/// The path of a decoding error and what is wrong there. serde's own message quotes the value.
fn place_of(error: &serde_path_to_error::Error<serde_json::Error>) -> String {
    let inner = error.inner();
    let message = inner.to_string();
    let missing = message
        .strip_prefix("missing field `")
        .and_then(|rest| rest.split_once('`'));
    let what = match missing {
        Some((field, _)) => format!("missing field `{field}`"),
        None if inner.is_data() => "unexpected value".to_owned(),
        None => "not JSON".to_owned(),
    };
    format!("{}: {what}", error.path())
}

/// The error a provider put in its answer, where the ones read here put theirs: `error` (AI
/// providers, CoinGecko), `finance.error` and `chart.error` (Yahoo), `status` (CoinGecko, Nasdaq),
/// or a bare `code` with a `message` (Géoplateforme).
fn refusal(body: &Value) -> Option<AnswerError> {
    let found = [
        body.get("error"),
        body.pointer("/finance/error"),
        body.pointer("/chart/error"),
        body.get("status")
            .filter(|status| status.get("error_code").is_some()),
        body.get("message").and(body.get("code")).map(|_| body),
    ];
    found
        .into_iter()
        .flatten()
        .find(|error| match error {
            Value::Null | Value::Bool(false) => false,
            Value::String(text) => !text.is_empty(),
            Value::Object(fields) => !fields.is_empty(),
            _ => true,
        })
        .map(refused)
}

/// The refusal an error object stands for, by its code.
pub fn refused(error: &Value) -> AnswerError {
    let details = error
        .get("status")
        .filter(|s| s.is_object())
        .unwrap_or(error);
    let code = ["error_code", "code", "type", "status"]
        .into_iter()
        .find_map(|name| match details.get(name)? {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
        // A code is a word or two: anything longer is a sentence, which may quote the request.
        .filter(|code| {
            code.len() <= 60
                && code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " _-.".contains(c))
        });
    match code.as_deref() {
        Some(
            "429"
            | "529"
            | "rate_limit_error"
            | "rate_limit_exceeded"
            | "overloaded_error"
            | "Too Many Requests",
        ) => AnswerError::RateLimited {
            status: 429,
            retry_after: None,
        },
        Some(code) => AnswerError::Refused(code.to_owned()),
        None => AnswerError::Refused("no code given".to_owned()),
    }
}

/// A field that must be there and may be null: left out, it was renamed.
pub fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(from)
}

/// A field only some callers need, with `#[serde(default)]`: they ask with [`Field::needed`].
#[derive(Debug, Clone, Default)]
pub enum Field<T> {
    #[default]
    LeftOut,
    Given(Option<T>),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Option::deserialize(from).map(Self::Given)
    }
}

impl<T> Field<T> {
    pub fn needed(self, provider: &'static str, place: &str) -> Result<Option<T>, AnswerError> {
        match self {
            Self::Given(value) => Ok(value),
            Self::LeftOut => Err(unexpected(provider, place)),
        }
    }
}

/// One entry of a list, decoded on its own so that a bad one does not lose the others. Read the
/// list with [`rows`] or [`rows_in_place`].
#[derive(Debug, Clone)]
pub struct Row<T>(Result<T, String>);

impl<'de, T: DeserializeOwned> Deserialize<'de> for Row<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(from)?;
        Ok(Self(
            serde_path_to_error::deserialize(value).map_err(|e| place_of(&e)),
        ))
    }
}

/// The entries of `list`, None in the place of an unreadable one. Unreadable ones are logged, and
/// a list with nothing else is an error.
pub fn rows_in_place<T>(
    provider: &'static str,
    list: &str,
    rows: Vec<Row<T>>,
) -> Result<Vec<Option<T>>, AnswerError> {
    let total = rows.len();
    let mut unreadable = 0_usize;
    let mut first = None;
    let mut read = Vec::with_capacity(total);
    for Row(row) in rows {
        match row {
            Ok(row) => read.push(Some(row)),
            Err(place) => {
                unreadable += 1;
                first.get_or_insert(place);
                read.push(None);
            }
        }
    }
    let Some(place) = first else {
        return Ok(read);
    };
    let place = place.strip_prefix(".: ").unwrap_or(&place);
    let error = unexpected(
        provider,
        &format!("{list}[] ({unreadable} of {total}) {place}"),
    );
    if unreadable == total {
        Err(error)
    } else {
        Ok(read)
    }
}

/// The readable entries of `list`, as [`rows_in_place`].
pub fn rows<T>(
    provider: &'static str,
    list: &str,
    entries: Vec<Row<T>>,
) -> Result<Vec<T>, AnswerError> {
    Ok(rows_in_place(provider, list, entries)?
        .into_iter()
        .flatten()
        .collect())
}

/// [`rows`], for a list the provider writes as an object.
pub fn keyed_rows<T>(
    provider: &'static str,
    list: &str,
    entries: BTreeMap<String, Row<T>>,
) -> Result<BTreeMap<String, T>, AnswerError> {
    let (keys, entries): (Vec<String>, Vec<Row<T>>) = entries.into_iter().unzip();
    Ok(keys
        .into_iter()
        .zip(rows_in_place(provider, list, entries)?)
        .filter_map(|(key, entry)| Some((key, entry?)))
        .collect())
}

/// A JSON number with the digits it was written with.
#[derive(Debug, Clone, Copy)]
pub struct Exact(pub Decimal);

impl<'de> Deserialize<'de> for Exact {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        read_decimal::from_json_number(&Value::deserialize(from)?)
            .map(Self)
            .ok_or_else(|| D::Error::custom("not a number"))
    }
}

/// A JSON number at the scale Java gave a double (`json_double`).
#[derive(Debug, Clone, Copy)]
pub struct Double(pub Decimal);

impl<'de> Deserialize<'de> for Double {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        json_double(&Value::deserialize(from)?)
            .map(Self)
            .ok_or_else(|| D::Error::custom("not a number"))
    }
}
