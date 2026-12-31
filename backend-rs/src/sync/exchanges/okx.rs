//! OKX balance reads for trading, funding, Simple Earn, On-chain Earn and ETH/SOL staking.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::SecondsFormat;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Url;
use reqwest::header::{HeaderMap, HeaderValue};
use rust_decimal::Decimal;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use sha2::Sha256;

use super::model::{ExchangeCredentials, ExchangePosition, ExchangeType, Product};
use super::port::{self, ExchangePort};
use crate::AppState;
use crate::clock::AppClock;
use crate::config::Config;
use crate::error::AppError;
use crate::http::body::{ReadBodyError, read_capped_bytes};
use crate::ledger::sync_error::{JobError, JobResult, SyncError, SyncErrorKind};
use crate::ledger::sync_values::{java_is_blank, java_strip};

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const REGIONS: &[&str] = &["GLOBAL", "EEA", "US"];
const TRADING: &str = "/api/v5/account/balance";
const FUNDING: &str = "/api/v5/asset/balances";
const SAVINGS: &str = "/api/v5/finance/savings/balance";
const ORDERS: &str = "/api/v5/finance/staking-defi/orders-active";

struct Receipt {
    path: &'static str,
    symbol: &'static str,
    underlying: &'static str,
}

const RECEIPTS: [Receipt; 2] = [
    Receipt {
        path: "/api/v5/finance/staking-defi/eth/balance",
        symbol: "BETH",
        underlying: "ETH",
    },
    Receipt {
        path: "/api/v5/finance/staking-defi/sol/balance",
        symbol: "OKSOL",
        underlying: "SOL",
    },
];

type Balances = BTreeMap<String, Decimal>;

pub(super) fn http_client() -> reqwest::Client {
    // Custom authentication headers must never be forwarded to a redirect target.
    crate::http::http_client_builder(Some(TIMEOUT))
        .retry(reqwest::retry::never())
        .user_agent("Picsou")
        .build()
        .expect("the OKX HTTP client builds with the default TLS backend")
}

pub struct Okx<'a> {
    http: &'a reqwest::Client,
    config: &'a Config,
    clock: &'a AppClock,
}

impl<'a> Okx<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self {
            http: &state.sync.exchanges.okx_http,
            config: &state.config,
            clock: &state.clock,
        }
    }

    async fn fetch(
        &self,
        base_url: &Url,
        path: &str,
        credentials: &ExchangeCredentials,
    ) -> JobResult<Vec<Value>> {
        let url = format!("{}{path}", base_url.as_str().trim_end_matches('/'));
        let response = self
            .http
            .get(url)
            .headers(signed_headers(self.clock, credentials, path)?)
            .send()
            .await
            .map_err(|e| transport_failure(path, &e))?;
        let status = response.status().as_u16();
        let body = read_capped_bytes(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|err| match err {
                ReadBodyError::Transport(e) => transport_failure(path, &e),
                ReadBodyError::TooLarge { .. } => unexpected_client_failure(path, "body too large"),
            })?;
        parse_envelope(path, status, &body)
    }
}

fn host_for_region<'a>(config: &'a Config, region: Option<&str>) -> JobResult<&'a str> {
    match region {
        Some("GLOBAL") => Ok(&config.okx_global_base_url),
        Some("EEA") => Ok(&config.okx_eea_base_url),
        Some("US") => Ok(&config.okx_us_base_url),
        _ => Err(SyncError::uncoded("Missing or unsupported OKX region.").into()),
    }
}

#[async_trait]
impl ExchangePort for Okx<'_> {
    fn requires_api_passphrase(&self) -> bool {
        true
    }

    fn regions(&self) -> &'static [&'static str] {
        REGIONS
    }

    async fn test_connection(&self, credentials: &ExchangeCredentials) -> JobResult<bool> {
        // Refuse unreadable or out-of-range balances before the service touches the session.
        let positions = self.fetch_positions(credentials).await?;
        port::quantities_in_range(ExchangeType::Okx, &positions)?;
        Ok(true)
    }

    async fn fetch_positions(
        &self,
        credentials: &ExchangeCredentials,
    ) -> JobResult<Vec<ExchangePosition>> {
        let host = host_for_region(self.config, credentials.region.as_deref())?;
        let base_url = Url::parse(host)
            .map_err(|_| unexpected_client_failure(TRADING, "invalid request URL"))?;
        let mut spot = trading_balances(&self.fetch(&base_url, TRADING, credentials).await?)?;
        for (currency, quantity) in currency_balances(
            &self.fetch(&base_url, FUNDING, credentials).await?,
            "bal",
            FUNDING,
        )? {
            add_balance(&mut spot, currency, quantity, FUNDING)?;
        }
        let lending = currency_balances(
            &self.fetch(&base_url, SAVINGS, credentials).await?,
            "amt",
            SAVINGS,
        )?;
        let mut staking = order_balances(&self.fetch(&base_url, ORDERS, credentials).await?)?;
        for receipt in &RECEIPTS {
            receipt.check_earn(&lending, &staking)?;
            let rows = self.fetch(&base_url, receipt.path, credentials).await?;
            receipt.reconcile(&rows, &mut spot, &mut staking)?;
        }
        let positions = positions(spot, staking, lending);
        tracing::info!("OKX: fetched {} non-zero positions", positions.len());
        Ok(positions)
    }
}

fn signed_headers(
    clock: &AppClock,
    credentials: &ExchangeCredentials,
    path: &str,
) -> JobResult<HeaderMap> {
    let secret = credentials
        .api_secret
        .as_deref()
        .filter(|secret| !secret.is_empty())
        .ok_or_else(|| unexpected_client_failure(path, "missing API secret"))?;
    let passphrase = credentials
        .api_passphrase
        .as_deref()
        .ok_or_else(|| unexpected_client_failure(path, "missing API passphrase"))?;
    let timestamp = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| unexpected_client_failure(path, "unusable API secret"))?;
    mac.update(format!("{timestamp}GET{path}").as_bytes());
    let signature = STANDARD.encode(mac.finalize().into_bytes());
    let mut headers = HeaderMap::new();
    headers.insert("accept", HeaderValue::from_static("application/json"));
    for (name, value) in [
        ("ok-access-key", credentials.api_key.as_str()),
        ("ok-access-sign", &signature),
        ("ok-access-timestamp", &timestamp),
        ("ok-access-passphrase", passphrase),
    ] {
        let mut value = HeaderValue::from_str(value)
            .map_err(|_| unexpected_client_failure(path, "invalid header value"))?;
        value.set_sensitive(true);
        headers.insert(name, value);
    }
    Ok(headers)
}

fn transport_failure(path: &str, error: &reqwest::Error) -> JobError {
    if error.is_timeout() {
        return SyncError::uncoded(format!("OKX request for {path} timed out."))
            .kind(SyncErrorKind::NETWORK)
            .into();
    }
    if error.is_connect() || error.is_request() {
        return SyncError::uncoded(format!("Could not reach OKX for {path}."))
            .kind(SyncErrorKind::NETWORK)
            .into();
    }
    let kind = if error.is_builder() {
        "request builder"
    } else if error.is_body() || error.is_decode() {
        "response body"
    } else {
        "client"
    };
    unexpected_client_failure(path, kind)
}

fn unexpected_client_failure(path: &str, kind: &str) -> JobError {
    // Client error sources can contain credentials. Pass only a local category to the service.
    AppError::internal(format!("OKX request for {path} failed with {kind}")).into()
}

fn parse_envelope(path: &str, status: u16, body: &[u8]) -> JobResult<Vec<Value>> {
    let body = body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(body);
    let StrictJson(mut envelope) = serde_json::from_slice(body).map_err(|_| {
        SyncError::uncoded(format!(
            "OKX returned unreadable JSON for {path} (HTTP {status})."
        ))
        .kind(SyncErrorKind::FormatChanged)
    })?;
    let code = envelope.get("code").and_then(Value::as_str);
    if let Some(code) = code.filter(|code| *code != "0") {
        return Err(api_failure(path, status, code));
    }
    if status != 200 {
        return Err(api_failure(path, status, ""));
    }
    if code.is_none() {
        return Err(invalid_shape(path, "code"));
    }
    match envelope.as_object_mut().and_then(|map| map.remove("data")) {
        Some(Value::Array(rows)) => Ok(rows),
        _ => Err(invalid_shape(path, "data")),
    }
}

fn api_failure(path: &str, status: u16, code: &str) -> JobError {
    // The upstream message and unrecognised codes can echo credentials.
    if code == "50119" {
        return SyncError::with_code("OKX_REGION_MISMATCH", "The OKX API key does not exist in the selected region (50119). Choose the region where the key was created.").into();
    }
    let message = match code {
        "50100" => "The OKX API key is frozen (50100).",
        "50102" => "OKX rejected the request timestamp (50102). Check the server clock.",
        "50105" => "The OKX API passphrase is incorrect (50105).",
        "50110" => "The request IP address is not on the API key's allowlist (50110).",
        "50111" => "OKX rejected the API key (50111).",
        "50113" => "OKX rejected the request signature (50113).",
        "50011" => "OKX rate-limited the sync (50011). Please try again later.",
        "51024" => {
            "OKX refused the request for this account (51024): check the account's status and region on OKX."
        }
        _ if status == 429 => {
            &format!("OKX rate-limited {path} (HTTP 429). Please try again later.")
        }
        _ => &format!("OKX rejected {path} (HTTP {status})."),
    };
    let kind = match code {
        "50011" => SyncErrorKind::RateLimited,
        // OKX names most refusals in a 200.
        _ if status == 200 => SyncErrorKind::Refused,
        _ => SyncErrorKind::of_status(status),
    };
    SyncError::uncoded(message).kind(kind).into()
}

fn trading_balances(rows: &[Value]) -> JobResult<Balances> {
    let [account] = rows else {
        return Err(invalid_shape(TRADING, "data"));
    };
    let details = array(account, "details", TRADING)?;
    let total = amount(account, "totalEq", TRADING)?;
    let balances = currency_balances(details, "eq", TRADING)?;
    if balances.is_empty() && !matches!(total, Amount::Zero) {
        return Err(SyncError::uncoded(format!(
            "OKX returned no non-zero details with non-zero totalEq for {TRADING}."
        ))
        .into());
    }
    Ok(balances)
}

fn currency_balances(rows: &[Value], field: &str, path: &str) -> JobResult<Balances> {
    let mut balances = Balances::new();
    for row in rows {
        let symbol = currency(row, path)?;
        let quantity = balance(row, field, path)?;
        if balances.insert(symbol, quantity).is_some() {
            return Err(invalid_shape(path, "duplicate ccy"));
        }
    }
    balances.retain(|_, quantity| !quantity.is_zero());
    Ok(balances)
}

fn order_balances(rows: &[Value]) -> JobResult<Balances> {
    let mut balances = Balances::new();
    let mut order_ids = HashSet::new();
    for row in rows {
        let id = text(row, "ordId")
            .filter(|id| !java_is_blank(id))
            .ok_or_else(|| invalid_shape(ORDERS, "ordId"))?;
        if !order_ids.insert(id) {
            return Err(invalid_shape(ORDERS, "duplicate ordId"));
        }
        let investments = array(row, "investData", ORDERS)?;
        if investments.is_empty() {
            return Err(invalid_shape(ORDERS, "investData"));
        }
        for investment in investments {
            let symbol = currency(investment, ORDERS)?;
            let quantity = balance(investment, "amt", ORDERS)?;
            add_balance(&mut balances, symbol, quantity, ORDERS)?;
        }
    }
    Ok(balances)
}

impl Receipt {
    fn check_earn(&self, lending: &Balances, staking: &Balances) -> JobResult<()> {
        let receipt = self.symbol;
        if lending.contains_key(receipt) || staking.contains_key(receipt) {
            return Err(SyncError::with_code("OKX_STAKING_RECEIPT_IN_EARN", format!(
                    "OKX reported {receipt} in Simple Earn or On-chain Earn. Picsou cannot tell whether the dedicated staking balance already includes it. Redeem {receipt} from Earn to your funding account, then reconnect or sync again."
                )).into());
        }
        Ok(())
    }

    fn reconcile(
        &self,
        rows: &[Value],
        spot: &mut Balances,
        staking: &mut Balances,
    ) -> JobResult<()> {
        let quantity = match rows {
            [] => Decimal::ZERO,
            [row] => {
                if currency(row, self.path)? != self.symbol {
                    return Err(invalid_shape(self.path, "ccy"));
                }
                balance(row, "amt", self.path)?
            }
            _ => return Err(invalid_shape(self.path, "multiple staking balances")),
        };
        // The dedicated balance already includes receipts held in trading and funding.
        if spot.remove(self.symbol).is_some_and(|spot| spot > quantity) {
            return Err(SyncError::uncoded(format!(
                "Picsou cannot reconcile OKX {} balances. The combined trading and funding balance exceeds the dedicated staking balance.",
                self.symbol
            )).into());
        }
        add_balance(staking, self.underlying.into(), quantity, self.path)
    }
}

fn positions(spot: Balances, staking: Balances, lending: Balances) -> Vec<ExchangePosition> {
    [
        (Product::Spot, spot),
        (Product::Staking, staking),
        (Product::Lending, lending),
    ]
    .into_iter()
    .flat_map(|(product, balances)| {
        balances
            .into_iter()
            .map(move |(symbol, quantity)| ExchangePosition {
                product,
                symbol,
                quantity,
                principal: None,
                interest: None,
            })
    })
    .collect()
}

fn add_balance(
    balances: &mut Balances,
    currency: String,
    quantity: Decimal,
    path: &str,
) -> JobResult<()> {
    if !quantity.is_zero() {
        let total = balances.entry(currency).or_default();
        *total = exact_sum(*total, quantity).ok_or_else(|| invalid_shape(path, "balance total"))?;
    }
    Ok(())
}

fn exact_sum(left: Decimal, right: Decimal) -> Option<Decimal> {
    // Decimal::checked_add can round 100 + 1e-28 to 100. Align the coefficients
    // of both nonnegative quantities and reject sums that cannot fit exactly.
    let scale = left.scale().max(right.scale());
    let lhs = left
        .mantissa()
        .checked_mul(10_i128.pow(scale - left.scale()))?;
    let rhs = right
        .mantissa()
        .checked_mul(10_i128.pow(scale - right.scale()))?;
    exact_decimal(lhs.checked_add(rhs)?, i64::from(scale))
}

fn exact_decimal(mut coefficient: i128, mut scale: i64) -> Option<Decimal> {
    if coefficient == 0 {
        return Some(Decimal::ZERO);
    }
    while scale > 0 && coefficient % 10 == 0 {
        coefficient /= 10;
        scale -= 1;
    }
    if scale < 0 {
        let factor = 10_i128.checked_pow(u32::try_from(scale.checked_neg()?).ok()?)?;
        coefficient = coefficient.checked_mul(factor)?;
        scale = 0;
    }
    Decimal::try_from_i128_with_scale(coefficient, u32::try_from(scale).ok()?).ok()
}

enum Amount {
    Zero,
    Negative,
    Positive(Option<Decimal>),
}

fn parse_amount(text: &str) -> Option<Amount> {
    // Decimal::from_str_exact rejects exponents (1e-8) and excess fractional
    // zeros (1.00000000000000000000000000000000), and accepts underscores (1_0).
    // Decimal::from_scientific rounds 1.23456789012345678901234567891e1 and
    // rejects 10e-29. Validate the spelling and use the adjusted scale.
    // Trading totalEq only needs its sign, and even a liability outside
    // Decimal's range (-1e-29) needs the negative balance diagnostic.
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, i64::from(exponent.parse::<i32>().ok()?)),
        None => (text, 0),
    };
    let digits = mantissa.strip_prefix(['+', '-']).unwrap_or(mantissa);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let scale = i64::from(i32::try_from(i64::try_from(fraction.len()).ok()? - exponent).ok()?);
    let significant = digits.trim_end_matches('0');
    if significant.is_empty() {
        return Some(Amount::Zero);
    }
    if mantissa.starts_with('-') {
        return Some(Amount::Negative);
    }
    let trailing_zeros = i64::try_from(digits.len() - significant.len()).ok()?;
    let quantity = significant
        .parse::<i128>()
        .ok()
        .and_then(|coefficient| exact_decimal(coefficient, scale - trailing_zeros));
    Some(Amount::Positive(quantity))
}

fn text<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row.get(field).and_then(Value::as_str)
}

fn amount(row: &Value, field: &str, path: &str) -> JobResult<Amount> {
    text(row, field)
        .and_then(parse_amount)
        .ok_or_else(|| invalid_shape(path, field))
}

fn balance(row: &Value, field: &str, path: &str) -> JobResult<Decimal> {
    match amount(row, field, path)? {
        Amount::Zero => Ok(Decimal::ZERO),
        Amount::Positive(Some(quantity)) => Ok(quantity),
        Amount::Positive(None) => Err(invalid_shape(path, field)),
        Amount::Negative if path == TRADING => Err(SyncError::with_code("OKX_NEGATIVE_BALANCE", format!(
                "OKX returned a negative {field} for {path}. Picsou does not support exchange liabilities. Repay the borrowed balance on OKX, then reconnect or sync again."
            )).into()),
        Amount::Negative => Err(invalid_shape(path, &format!("negative {field}"))),
    }
}

fn currency(row: &Value, path: &str) -> JobResult<String> {
    text(row, "ccy")
        .map(java_strip)
        .filter(|currency| !currency.is_empty())
        .map(str::to_uppercase)
        .ok_or_else(|| invalid_shape(path, "ccy"))
}

fn array<'a>(row: &'a Value, field: &str, path: &str) -> JobResult<&'a [Value]> {
    row.get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| invalid_shape(path, field))
}

fn invalid_shape(path: &str, field: &str) -> JobError {
    SyncError::uncoded(format!("OKX returned unexpected {field} for {path}."))
        .kind(SyncErrorKind::FormatChanged)
        .into()
}

/// Read the full JSON tree to reject duplicate names, including in unused upstream fields.
/// With arbitrary precision, serde_json visits in-range integers as scalars and other numbers
/// via its private map representation. Neither is usable as an OKX string field.
struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor).map(Self)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON with unique object keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut result = Map::new();
        while let Some((key, StrictJson(value))) = map.next_entry::<String, StrictJson>()? {
            if result.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate JSON key"));
            }
        }
        Ok(Value::Object(result))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut result = Vec::new();
        while let Some(StrictJson(value)) = seq.next_element()? {
            result.push(value);
        }
        Ok(Value::Array(result))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
}
