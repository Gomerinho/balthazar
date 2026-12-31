//! KrakenAdapter: POST /0/private/Balance signed with Kraken's API-Sign (HMAC-SHA512 over the
//! URI path and the SHA-256 of nonce + body, keyed by the base64-decoded secret). The key needs
//! the "Query Funds" permission only. Balance lists spot and earn balances alike; an earn balance
//! carries a suffix (DOT.S, XBT.M, ETH2.S...) and is reported as STAKING of its base asset. Any
//! other suffix (.T, tokenized assets) is not a crypto position: it is skipped, not synced.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use rust_decimal::Decimal;
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};

use super::model::{ExchangeCredentials, ExchangePosition, ExchangeType, Product};
use super::port::{ExchangePort, checked_quantity_sum, describe, is_blank, is_json};
use crate::AppState;
use crate::clock::AppClock;
use crate::error::AppError;
use crate::http::body::{ReadBodyError, read_capped_bytes};
use crate::ledger::sync_error::{JobError, JobResult, SyncError, SyncErrorKind};
use crate::read_decimal;

const TIMEOUT: Duration = Duration::from_secs(10);
const BALANCE_PATH: &str = "/0/private/Balance";
const MAX_RESPONSE_BYTES: usize = 256 * 1024;

/// The last nonce sent, held across the request. Kraken refuses a nonce that is not above the
/// key's previous one: adding an exchange calls Balance twice (connection test, then sync) within
/// one millisecond, and two syncs can overlap, so calls are numbered and sent one at a time.
static LAST_NONCE: tokio::sync::Mutex<u64> = tokio::sync::Mutex::const_new(0);

/// Epoch milliseconds, or one above the last nonce when the clock has not moved past it.
fn next_nonce(last: u64, now_millis: i64) -> u64 {
    u64::try_from(now_millis).unwrap_or(0).max(last + 1)
}

const REJECTED: &str =
    "Kraken rejected the API key. Check that it is active and has the \"Query Funds\" permission.";
const NOT_BASE64: &str =
    "This Kraken API secret is not valid. Copy the private key again from Kraken.";
/// Kraken's fee credits: a balance, but not an asset.
const FEE_CREDITS: &str = "KFEE";

/// Kraken's legacy asset codes, and its own names for BTC, DOGE and XNO (Nano, listed under its
/// pre-rebrand code).
const LEGACY_NAMES: &[(&str, &str)] = &[
    ("XXBT", "BTC"),
    ("XBT", "BTC"),
    ("XXDG", "DOGE"),
    ("XDG", "DOGE"),
    ("XETH", "ETH"),
    ("XETC", "ETC"),
    ("XLTC", "LTC"),
    ("XMLN", "MLN"),
    ("XREP", "REP"),
    ("XXLM", "XLM"),
    ("XXMR", "XMR"),
    ("XXRP", "XRP"),
    ("XZEC", "ZEC"),
    ("NANO", "XNO"),
    ("ZAUD", "AUD"),
    ("ZCAD", "CAD"),
    ("ZCHF", "CHF"),
    ("ZEUR", "EUR"),
    ("ZGBP", "GBP"),
    ("ZJPY", "JPY"),
    ("ZKRW", "KRW"),
    ("ZUSD", "USD"),
];

/// Tickers this adapter synced before LEGACY_NAMES mapped them.
const RENAMED_TICKERS: &[(&str, &str)] = &[("NANO", "XNO")];

pub struct Kraken<'a> {
    http: &'a reqwest::Client,
    base_url: &'a str,
    clock: &'a AppClock,
}

impl<'a> Kraken<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self {
            http: &state.sync.exchanges.http,
            base_url: state.config.sync_url("kraken"),
            clock: &state.clock,
        }
    }

    /// The signed balance read: the `result` object, or the failure Kraken reported.
    async fn balance(
        &self,
        credentials: &ExchangeCredentials,
    ) -> JobResult<serde_json::Map<String, Value>> {
        let secret = credentials
            .api_secret
            .as_deref()
            .ok_or_else(|| AppError::internal("Kraken signing failed: no API secret"))?;
        let mut last_nonce = LAST_NONCE.lock().await;
        *last_nonce = next_nonce(*last_nonce, self.clock.now().timestamp_millis());
        let nonce = last_nonce.to_string();
        let body = format!("nonce={nonce}");
        let signature = sign(secret, BALANCE_PATH, &nonce, &body)
            .ok_or_else(|| SyncError::uncoded(NOT_BASE64))?;
        let url = format!("{}{BALANCE_PATH}", self.base_url.trim_end_matches('/'));
        let response = self
            .http
            .post(url)
            .header("API-Key", &credentials.api_key)
            .header("API-Sign", signature)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| AppError::internal(describe(&e)))?;
        let status = response.status();
        let json = is_json(&response);
        let bytes = read_capped_bytes(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|e| match e {
                ReadBodyError::Transport(err) => AppError::internal(describe(&err)),
                ReadBodyError::TooLarge { .. } => {
                    AppError::internal(format!("unreadable body from POST {BALANCE_PATH}"))
                }
            })?;
        drop(last_nonce);
        if !status.is_success() {
            return Err(AppError::internal(format!("{status} from POST {BALANCE_PATH}")).into());
        }
        if is_blank(&bytes) {
            return Err(SyncError::uncoded(format!(
                "Kraken returned an empty response for {BALANCE_PATH}."
            ))
            .kind(SyncErrorKind::FormatChanged)
            .into());
        }
        let unreadable = || {
            SyncError::uncoded(format!(
                "Kraken returned an unreadable response for {BALANCE_PATH}."
            ))
            .kind(SyncErrorKind::FormatChanged)
        };
        if !json {
            return Err(unreadable().into());
        }
        let Ok(Value::Object(mut envelope)) = serde_json::from_slice::<Value>(&bytes) else {
            return Err(unreadable().into());
        };
        let errors: Vec<String> = match envelope.get("error") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned).ok_or_else(unreadable))
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(unreadable().into()),
        };
        // Kraken prefixes each entry with its severity: "E" fails the call, "W" rides along with a
        // valid result.
        let (warnings, failures): (Vec<_>, Vec<_>) =
            errors.iter().partition(|e| e.starts_with('W'));
        if let Some(first) = failures.first() {
            return Err(error_of(first));
        }
        for warning in warnings {
            tracing::warn!("Kraken: {warning} on {BALANCE_PATH}");
        }
        match envelope.remove("result") {
            Some(Value::Object(result)) => Ok(result),
            _ => Err(unreadable().into()),
        }
    }
}

/// Kraken's API-Sign: None when the secret is not base64, which Kraken always issues.
pub fn sign(secret: &str, path: &str, nonce: &str, body: &str) -> Option<String> {
    let key = STANDARD.decode(secret.trim()).ok()?;
    let digest = Sha256::digest(format!("{nonce}{body}").as_bytes());
    let mut mac = Hmac::<Sha512>::new_from_slice(&key).expect("HMAC takes any key length");
    mac.update(path.as_bytes());
    mac.update(&digest);
    Some(STANDARD.encode(mac.finalize().into_bytes()))
}

/// A Kraken error code ("EAPI:Invalid key") as a fetch failure.
fn error_of(code: &str) -> JobError {
    match code {
        "EAPI:Invalid key" | "EAPI:Invalid signature" | "EGeneral:Permission denied" => {
            SyncError::uncoded(REJECTED)
                .kind(SyncErrorKind::Refused)
                .into()
        }
        "EAPI:Invalid nonce" => SyncError::uncoded(
            "Kraken refused the request nonce. Use an API key dedicated to Picsou, then try again.",
        )
        .into(),
        "EAPI:Rate limit exceeded" | "EGeneral:Too many requests" => {
            SyncError::uncoded("Kraken rate-limited the sync. Please try again later.")
                .kind(SyncErrorKind::RateLimited)
                .into()
        }
        other => AppError::internal(format!("Kraken error {other}")).into(),
    }
}

/// Kraken Earn suffixes: staked (.S), opt-in rewards (.M), parachain (.P), yield-bearing (.B),
/// auto earn (.F).
const EARN_SUFFIXES: [&str; 5] = ["S", "M", "P", "B", "F"];

/// The product and the asset a Balance key stands for: "DOT.S" is STAKING DOT, "XXBT" SPOT BTC.
/// None for a suffix that is neither earn nor .HOLD, such as .T (tokenized assets).
fn position_of(key: &str) -> Option<(Product, String)> {
    let upper = key.trim().to_ascii_uppercase();
    let (base, product) = match upper.split_once('.') {
        Some((base, "HOLD")) => (base.to_owned(), Product::Spot),
        Some((base, suffix)) if EARN_SUFFIXES.contains(&suffix) => {
            (base.to_owned(), Product::Staking)
        }
        Some(_) => return None,
        None => (upper, Product::Spot),
    };
    // ETH2 is Kraken's staked ETH, with or without the .S suffix.
    let (base, product) = if base == "ETH2" {
        ("ETH".to_owned(), Product::Staking)
    } else {
        (base, product)
    };
    let symbol = LEGACY_NAMES
        .iter()
        .find(|(legacy, _)| *legacy == base)
        .map_or(base.clone(), |(_, name)| (*name).to_owned());
    Some((product, symbol))
}

#[async_trait]
impl ExchangePort for Kraken<'_> {
    fn renamed_tickers(&self) -> &'static [(&'static str, &'static str)] {
        RENAMED_TICKERS
    }

    async fn fetch_positions(
        &self,
        credentials: &ExchangeCredentials,
    ) -> JobResult<Vec<ExchangePosition>> {
        let result = self.balance(credentials).await?;
        // DOT.S and DOT.P are both staked DOT: one position per (product, asset).
        let mut totals: BTreeMap<(Product, String), Decimal> = BTreeMap::new();
        for (asset, amount) in &result {
            let amount = read_decimal::from_json(amount).ok_or_else(|| {
                SyncError::uncoded("Kraken returned a balance that is not a number.")
            })?;
            if amount <= Decimal::ZERO || asset.trim().eq_ignore_ascii_case(FEE_CREDITS) {
                continue;
            }
            let Some(position) = position_of(asset) else {
                tracing::warn!("Kraken: skipped balance {asset}, not a spot or earn balance");
                continue;
            };
            let total = totals.entry(position).or_insert(Decimal::ZERO);
            *total = checked_quantity_sum(ExchangeType::Kraken, *total, amount)?;
        }
        let positions: Vec<ExchangePosition> = totals
            .into_iter()
            .map(|((product, symbol), quantity)| ExchangePosition {
                product,
                ..ExchangePosition::spot(symbol, quantity)
            })
            .collect();
        tracing::info!("Kraken: fetched {} non-zero positions", positions.len());
        Ok(positions)
    }

    async fn test_connection(&self, credentials: &ExchangeCredentials) -> JobResult<bool> {
        // A Sync failure says what to fix (key, permission, nonce): the user sees it as is.
        match self.balance(credentials).await {
            Ok(_) => Ok(true),
            Err(error @ (JobError::Db(_) | JobError::App(_))) => {
                tracing::warn!("Kraken connection test failed: {error}");
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}
