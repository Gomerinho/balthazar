//! BinanceAdapter: GET /api/v3/account signed with HMAC-SHA256 over the query string. Spot
//! only: that endpoint does not cover Binance Earn.

use std::time::Duration;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use rust_decimal::Decimal;
use serde_json::Value;
use sha2::Sha256;

use super::model::{ExchangeCredentials, ExchangePosition, ExchangeType};
use super::port::{ExchangePort, checked_quantity_sum, describe, is_blank, is_json, scalar_text};
use crate::AppState;
use crate::clock::AppClock;
use crate::error::AppError;
use crate::http::body::{ReadBodyError, read_capped_bytes};
use crate::ledger::sync_error::{JobError, JobResult, SyncError, SyncErrorKind};
use crate::read_decimal;

const TIMEOUT: Duration = Duration::from_secs(10);
const ACCOUNT_PATH: &str = "/api/v3/account";
const MAX_RESPONSE_BYTES: usize = 256 * 1024;

pub struct Binance<'a> {
    http: &'a reqwest::Client,
    base_url: &'a str,
    clock: &'a AppClock,
}

impl<'a> Binance<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self {
            http: &state.sync.exchanges.http,
            base_url: state.config.sync_url("binance"),
            clock: &state.clock,
        }
    }

    /// The signed account read: Ok(None) for an empty body.
    async fn account(&self, credentials: &ExchangeCredentials) -> JobResult<Option<Value>> {
        let secret = credentials
            .api_secret
            .as_deref()
            .ok_or_else(|| AppError::internal("HMAC-SHA256 signing failed: no API secret"))?;
        let query = format!("timestamp={}", self.clock.now().timestamp_millis());
        let signature = sign(secret, &query);
        let url = format!(
            "{}{ACCOUNT_PATH}?{query}&signature={signature}",
            self.base_url.trim_end_matches('/')
        );
        let response = self
            .http
            .get(url)
            .header("X-MBX-APIKEY", &credentials.api_key)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| AppError::internal(describe(&e)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::internal(format!("{status} from GET {ACCOUNT_PATH}")).into());
        }
        let json = is_json(&response);
        let body = read_capped_bytes(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|e| match e {
                ReadBodyError::Transport(err) => AppError::internal(describe(&err)),
                ReadBodyError::TooLarge { .. } => {
                    AppError::internal(format!("unreadable body from GET {ACCOUNT_PATH}"))
                }
            })?;
        if is_blank(&body) {
            return Ok(None);
        }
        if !json {
            return Err(AppError::internal(format!(
                "unsupported content type from GET {ACCOUNT_PATH}"
            ))
            .into());
        }
        serde_json::from_slice(&body)
            .map(Some)
            .map_err(|_| AppError::internal(format!("unreadable body from GET {ACCOUNT_PATH}")))
            .map_err(JobError::App)
    }
}

/// HMAC-SHA256 of data under the secret, lower-case hex.
pub fn sign(secret: &str, data: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(data.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// JsonNode.asText(default): a missing or null node reads as the default, a container as "".
fn as_text(node: Option<&Value>, default: &str) -> String {
    match node {
        None | Some(Value::Null) => default.to_owned(),
        Some(value) => scalar_text(value).ok().flatten().unwrap_or_default(),
    }
}

fn amount(node: Option<&Value>) -> JobResult<Decimal> {
    let text = as_text(node, "0");
    read_decimal::from_text(&text)
        .ok_or_else(|| AppError::internal("Binance returned a balance that is not a number").into())
}

#[async_trait]
impl ExchangePort for Binance<'_> {
    async fn fetch_positions(
        &self,
        credentials: &ExchangeCredentials,
    ) -> JobResult<Vec<ExchangePosition>> {
        // Never an empty list for an unreadable response: "no body" read as "no coins" would
        // write a EUR 0 cliff into the net-worth history.
        let Some(response) = self.account(credentials).await? else {
            return Err(SyncError::uncoded(format!(
                "Binance returned an empty response for {ACCOUNT_PATH}."
            ))
            .kind(SyncErrorKind::FormatChanged)
            .into());
        };
        let mut holdings = Vec::new();
        if let Some(Value::Array(balances)) = response.get("balances") {
            for balance in balances {
                let asset = as_text(balance.get("asset"), "");
                let total = checked_quantity_sum(
                    ExchangeType::Binance,
                    amount(balance.get("free"))?,
                    amount(balance.get("locked"))?,
                )?;
                if total > Decimal::ZERO {
                    holdings.push(ExchangePosition::spot(asset.to_uppercase(), total));
                }
            }
        }
        tracing::info!("Binance: fetched {} non-zero holdings", holdings.len());
        Ok(holdings)
    }

    async fn test_connection(&self, credentials: &ExchangeCredentials) -> JobResult<bool> {
        match self.account(credentials).await {
            Ok(_) => Ok(true),
            Err(error) => {
                tracing::warn!("Binance connection test failed: {error}");
                Ok(false)
            }
        }
    }
}
