//! What the adapters share: the one error of the wallets, the HTTP exchange with a node, the
//! JSON-RPC envelope and the decoding of its result.

use std::time::Duration;

use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::AppState;
use crate::error::AppError;
use crate::http::body::{ReadBodyError, read_capped_bytes};

/// Every upstream call is bounded by this, as the Java adapters' WebClient timeouts.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
/// Solana's JSON-RPC error for a transaction version past `maxSupportedTransactionVersion`.
const UNSUPPORTED_TX_VERSION: i64 = -32015;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// No answer: connection, timeout or HTTP status.
    Network,
    RateLimit,
    /// The node answered an error of its own.
    Rpc,
    /// An answer that is not what the code knows how to read.
    Shape,
    /// The address or key itself is wrong.
    Address,
    /// Readable answers that do not explain the whole wallet.
    Incomplete,
    /// Nothing prices what the wallet holds.
    Price,
    Storage,
}

/// Why a wallet could not be read. The message goes to the logs: no address, no amount.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct WalletError {
    pub kind: ErrorKind,
    pub message: String,
}

impl WalletError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn shape(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Shape, message)
    }

    pub fn address(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Address, message)
    }

    pub fn incomplete(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Incomplete, message)
    }

    /// The same error, saying what was being read.
    pub fn during(self, what: &str) -> Self {
        Self::new(self.kind, format!("{what}: {}", self.message))
    }

    /// A routine sync problem, against one that needs the code or the database looked at.
    pub fn is_routine(&self) -> bool {
        !matches!(self.kind, ErrorKind::Shape | ErrorKind::Storage)
    }
}

impl From<AppError> for WalletError {
    fn from(error: AppError) -> Self {
        Self::new(ErrorKind::Storage, error.to_string())
    }
}

/// One asset held at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletBalance {
    pub symbol: String,
    pub amount: Decimal,
}

impl WalletBalance {
    pub fn new(symbol: &str, amount: Decimal) -> Self {
        Self {
            symbol: symbol.to_owned(),
            amount,
        }
    }
}

/// Extracts the numeric version from a `-32015` message (`Transaction version (N) ...`) so no
/// raw node text reaches the logs.
fn unsupported_tx_version(error: &Value) -> Option<&str> {
    let message = error.get("message").and_then(Value::as_str)?;
    let rest = message.split_once("Transaction version (")?.1;
    let version = rest.split_once(')')?.0;
    (!version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())).then_some(version)
}

/// The result of a JSON-RPC 2.0 response, null included. A missing one is an error: it must never
/// read as a 0 balance. The error's own text may quote the address, so only its code (and, for
/// `-32015`, the unsupported transaction version digits) is kept.
pub fn result_of(response: Option<Value>) -> Result<Value, WalletError> {
    let mut response = response.ok_or_else(|| WalletError::shape("RPC returned no response"))?;
    if let Some(error) = response.get("error").filter(|e| !e.is_null()) {
        return Err(match error.get("code").and_then(Value::as_i64) {
            Some(429) => WalletError::new(ErrorKind::RateLimit, "RPC error 429"),
            Some(UNSUPPORTED_TX_VERSION) => match unsupported_tx_version(error) {
                Some(version) => WalletError::shape(format!(
                    "unsupported transaction version {version} (RPC error {UNSUPPORTED_TX_VERSION})"
                )),
                None => WalletError::shape(format!(
                    "unsupported transaction version (RPC error {UNSUPPORTED_TX_VERSION})"
                )),
            },
            Some(code) => WalletError::new(ErrorKind::Rpc, format!("RPC error {code}")),
            None => WalletError::new(ErrorKind::Rpc, "RPC error without a code"),
        });
    }
    response
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| WalletError::shape("RPC response missing 'result'"))
}

/// An answer as the type that names what the code needs from it.
pub fn decode<T: DeserializeOwned>(value: Value, what: &str) -> Result<T, WalletError> {
    serde_json::from_value(value).map_err(|e| {
        // Serde quotes the value it refuses, which can be an address or an amount.
        let reason = e.to_string();
        let reason = if reason.starts_with("missing field") {
            reason.as_str()
        } else {
            "a value of another type or format"
        };
        WalletError::shape(format!("{what}: unexpected answer, {reason}"))
    })
}

/// Sends the request and parses the body; None when it is empty.
pub async fn send(request: reqwest::RequestBuilder) -> Result<Option<Value>, WalletError> {
    send_capped(request, MAX_RESPONSE_BYTES).await
}

/// [`send`] for an answer that is legitimately larger than a balance.
pub async fn send_capped(
    request: reqwest::RequestBuilder,
    max_bytes: usize,
) -> Result<Option<Value>, WalletError> {
    let response = request
        .timeout(CALL_TIMEOUT)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| failed_call(&e))?;
    let body = read_capped_bytes(response, max_bytes)
        .await
        .map_err(|e| match e {
            ReadBodyError::Transport(err) => failed_call(&err),
            ReadBodyError::TooLarge { limit } => {
                WalletError::shape(format!("unreadable body: response exceeds {limit} bytes"))
            }
        })?;
    if body.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| WalletError::shape(format!("unreadable body: {e}")))
}

/// Bitcoin URLs carry the address in their path, so they stay out of the logs.
fn failed_call(error: &reqwest::Error) -> WalletError {
    let (kind, message) = if error.is_timeout() {
        (ErrorKind::Network, "timeout".to_owned())
    } else if error.is_connect() {
        (ErrorKind::Network, "connection failed".to_owned())
    } else if let Some(status) = error.status() {
        let kind = if status == StatusCode::TOO_MANY_REQUESTS {
            ErrorKind::RateLimit
        } else {
            ErrorKind::Network
        };
        (kind, format!("HTTP {status}"))
    } else {
        (ErrorKind::Network, "request failed".to_owned())
    };
    WalletError::new(kind, message)
}

/// A POST of a JSON-RPC request.
pub fn post_json(state: &AppState, url: &str, request: &Value) -> reqwest::RequestBuilder {
    state.http.post(url).json(request)
}
