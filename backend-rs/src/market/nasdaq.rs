//! Nasdaq dividend calendar and history (NasdaqDividendProvider): declared future dividends
//! and payment dates for US listings, which Yahoo's history lacks.

use std::time::Duration;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

use super::answer::{self, AnswerError, Row, nullable};
use super::yahoo::{PATH_SEGMENT, transport_message};

const PROVIDER: &str = "Nasdaq";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY_BYTES: usize = 512 * 1024;
const MAX_ROWS: usize = 200;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
     Chrome/120.0.0.0 Safari/537.36";

/// NasdaqDividend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NasdaqDividend {
    pub ex_date: NaiveDate,
    pub payment_date: Option<NaiveDate>,
    pub record_date: Option<NaiveDate>,
    pub declaration_date: Option<NaiveDate>,
    pub amount: Decimal,
    pub currency: Option<String>,
}

/// fetchDividends: the symbol's dividend rows; an error for a failed call or an unusable body
/// (the caller keeps what it already knows), an empty list for a symbol with none.
#[tracing::instrument(name = "market", skip_all, fields(provider = "nasdaq"))]
pub async fn fetch_dividends(
    http: &reqwest::Client,
    base_url: &str,
    symbol: &str,
) -> Result<Vec<NasdaqDividend>, AnswerError> {
    if symbol.trim().is_empty() {
        return Ok(Vec::new());
    }
    let url = format!(
        "{}/api/quote/{}/dividends?assetclass=stocks",
        base_url.trim_end_matches('/'),
        percent_encoding::utf8_percent_encode(symbol, PATH_SEGMENT)
    );
    let response = http
        .get(url)
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", "https://www.nasdaq.com")
        .header("Referer", "https://www.nasdaq.com/")
        .header("User-Agent", USER_AGENT)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| AnswerError::Network(transport_message(&e)))?;
    dividends(answer::read(PROVIDER, response, MAX_BODY_BYTES).await?)
}

#[derive(Deserialize)]
struct Answer {
    status: Option<Status>,
    #[serde(deserialize_with = "nullable")]
    data: Option<Data>,
}

/// Nasdaq's own verdict, inside an HTTP 200.
#[derive(Deserialize)]
struct Status {
    #[serde(rename = "rCode")]
    code: Option<u16>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(deserialize_with = "nullable")]
    dividends: Option<Dividends>,
}

#[derive(Deserialize)]
struct Dividends {
    #[serde(deserialize_with = "nullable")]
    rows: Option<Vec<Row<DividendRow>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DividendRow {
    #[serde(deserialize_with = "us_date")]
    ex_or_eff_date: Option<NaiveDate>,
    #[serde(deserialize_with = "dollars")]
    amount: Option<Decimal>,
    #[serde(deserialize_with = "us_date")]
    payment_date: Option<NaiveDate>,
    #[serde(default, deserialize_with = "us_date")]
    record_date: Option<NaiveDate>,
    #[serde(default, deserialize_with = "us_date")]
    declaration_date: Option<NaiveDate>,
    currency: Option<String>,
}

/// A value Nasdaq writes as text, None for the null, the blank or the "N/A" it writes without one.
fn text<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(from)?
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty() && !text.eq_ignore_ascii_case("N/A")))
}

/// `02/14/2026`.
fn us_date<'de, D: Deserializer<'de>>(from: D) -> Result<Option<NaiveDate>, D::Error> {
    let Some(text) = text(from)? else {
        return Ok(None);
    };
    NaiveDate::parse_from_str(&text, "%m/%d/%Y")
        .ok()
        .filter(|_| text.len() == 10)
        .map(Some)
        .ok_or_else(|| D::Error::custom("not a date"))
}

/// `$1,234.56`.
fn dollars<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Decimal>, D::Error> {
    let Some(text) = text(from)? else {
        return Ok(None);
    };
    let number = text.replace(['$', ','], "");
    let number = number.trim();
    let amount = if number.contains(['e', 'E']) {
        Decimal::from_scientific(number)
    } else {
        number.parse()
    };
    amount
        .map(Some)
        .map_err(|_| D::Error::custom("not an amount"))
}

/// The rows of an answer. A row without an ex-date or an amount says nothing yet.
fn dividends(answer: Answer) -> Result<Vec<NasdaqDividend>, AnswerError> {
    if let Some(code) = answer.status.and_then(|s| s.code)
        && code != 200
    {
        return Err(AnswerError::Refused(format!("rCode {code}")));
    }
    let rows = answer.data.and_then(|d| d.dividends).and_then(|d| d.rows);
    let rows = answer::rows(PROVIDER, "data.dividends.rows", rows.unwrap_or_default())?;
    let mut parsed: Vec<NasdaqDividend> = rows
        .into_iter()
        .filter_map(|row| {
            Some(NasdaqDividend {
                ex_date: row.ex_or_eff_date?,
                payment_date: row.payment_date,
                record_date: row.record_date,
                declaration_date: row.declaration_date,
                amount: row.amount?,
                currency: row
                    .currency
                    .map(|c| c.trim().to_owned())
                    .filter(|c| !c.is_empty()),
            })
        })
        .collect();
    if parsed.len() > MAX_ROWS {
        parsed.sort_by_key(|d| d.ex_date);
        parsed.drain(..parsed.len() - MAX_ROWS);
    }
    Ok(parsed)
}
