//! RevolutAdapter: the revolut-auth sidecar's `POST /sync`, which hands over the snapshot the
//! member's interactive login harvested, and the best-effort poll of its `GET /progress/{member}`
//! while that call blocks. Its answers are read by their status, not by
//! their `detail` code, so it is called through SidecarHttp directly.

use std::str::FromStr;
use std::sync::LazyLock;
use std::time::Duration;
use tracing::Instrument;

use chrono::NaiveDate;
use http::{Method, StatusCode};
use regex::Regex;
use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value, json};

use super::progress::PhaseUpdate;
use crate::AppState;
use crate::connectors::sidecar::client::decode_failure;
use crate::connectors::sidecar::{CallError, JobError, SidecarHttp, SyncError};
use crate::error::AppError;
use crate::ledger::model::{AccountType, CategoryKind};
use crate::ledger::sidecar::SidecarTransaction;
use crate::read_decimal;

const SERVICE: &str = "revolut-auth";
/// Comfortably above the sidecar's own five-minute approval wait.
const SYNC_TIMEOUT: Duration = Duration::from_secs(480);
const POLL_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_DELAY: Duration = Duration::from_secs(1);
const POLL_PERIOD: Duration = Duration::from_secs(2);
pub const NO_RESPONSE: &str = "No response from the Revolut service. Please try again later.";
pub const GENERIC_FAILURE: &str = "Failed to sync Revolut accounts. Please try again later.";

static ISO_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("regex"));

#[derive(Debug, Clone, PartialEq)]
pub struct RevolutTxn {
    pub external_id: Option<String>,
    pub date: NaiveDate,
    pub description: Option<String>,
    pub amount: Decimal,
    pub counterparty: Option<String>,
    pub kind: Option<CategoryKind>,
    /// The leg's own currency; None means the pocket's.
    pub currency: Option<String>,
}

impl RevolutTxn {
    pub fn to_sidecar_transaction(&self, kind: Option<CategoryKind>) -> SidecarTransaction {
        SidecarTransaction {
            external_id: self.external_id.clone(),
            date: Some(self.date),
            description: self.description.clone(),
            amount: Some(self.amount),
            counterparty: self.counterparty.clone(),
            kind: kind.map(|k| k.as_str().to_owned()),
            currency: self.currency.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RevolutAccountData {
    pub external_id: Option<String>,
    pub name: Option<String>,
    pub account_type: AccountType,
    pub iban: Option<String>,
    /// None when Revolut left the balance out (or when a parent wallet has a child without one).
    pub balance: Option<Decimal>,
    pub currency: String,
    /// Set on pocket sub-accounts: the external id of their parent wallet.
    pub parent_external_id: Option<String>,
    pub txns: Vec<RevolutTxn>,
}

impl RevolutAccountData {
    /// The account's currency, EUR when blank.
    pub fn currency_code(&self) -> String {
        let trimmed = self.currency.trim();
        if trimmed.is_empty() {
            "EUR".to_owned()
        } else {
            trimmed.to_uppercase()
        }
    }
}

/// Stops the progress poll when the sync call ends, whichever way it ends.
struct Poller(tokio::task::JoinHandle<()>);

impl Drop for Poller {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn sync_error(message: &str) -> JobError {
    JobError::Sync(SyncError::uncoded(message))
}

fn coded(code: &str) -> JobError {
    JobError::Sync(SyncError::with_code(code, code))
}

fn unexpected(message: impl Into<String>) -> JobError {
    JobError::App(AppError::Internal(message.into()))
}

/// Fetches the wallets, pockets and vaults the member's interactive login harvested.
pub async fn sync(state: &AppState, member_id: i64) -> Result<Vec<RevolutAccountData>, JobError> {
    tracing::info!("Requesting Revolut sync via revolut-auth sidecar for member {member_id}");
    let http = SidecarHttp::new(state, SERVICE, "Revolut");
    let _poller = Poller(tokio::spawn(
        poll_progress(state.clone(), http.clone(), member_id).in_current_span(),
    ));
    let body = json!({ "memberId": member_id.to_string() });
    let response = match http
        .send(Method::POST, "/sync", Some(&body), SYNC_TIMEOUT)
        .await
    {
        Ok(response) => response,
        Err(CallError::Unauthorized(error)) => return Err(JobError::Sync(error)),
        Err(CallError::Timeout) => return Err(sync_error("REVOLUT_TIMEOUT")),
        Err(CallError::Unreachable) => return Err(sync_error(NO_RESPONSE)),
        Err(CallError::Transport(detail)) => {
            return Err(unexpected(format!("revolut-auth sidecar /sync: {detail}")));
        }
    };
    if !response.is_success() {
        return Err(map_status(response.status, member_id));
    }
    if response.body.iter().all(u8::is_ascii_whitespace) {
        return Err(sync_error(NO_RESPONSE));
    }
    let accounts = parse_accounts(&response.body)?;
    tracing::info!(
        "Revolut sync complete: {} account(s) for member {member_id}",
        accounts.len()
    );
    Ok(accounts)
}

fn map_status(status: StatusCode, member_id: i64) -> JobError {
    match status.as_u16() {
        401 => {
            tracing::warn!(
                "revolut-auth sidecar reports session expired (401) for member {member_id}"
            );
            coded("SESSION_EXPIRED")
        }
        408 => {
            tracing::warn!(
                "revolut-auth sidecar reports approval timeout (408) for member {member_id}"
            );
            sync_error("APPROVAL_TIMEOUT")
        }
        409 => {
            tracing::warn!(
                "revolut-auth sidecar reports a sync already in progress (409) for member {member_id}"
            );
            sync_error("SYNC_IN_PROGRESS")
        }
        403 => {
            tracing::warn!(
                "revolut-auth sidecar reports Revolut asked for a human verification (403) for member {member_id}"
            );
            coded("HUMAN_VERIFICATION_REQUIRED")
        }
        424 => {
            tracing::warn!(
                "revolut-auth sidecar reports an unrecognised login page (424) for member {member_id}"
            );
            coded("UPSTREAM_FORMAT_CHANGED")
        }
        503 => {
            tracing::warn!(
                "revolut-auth sidecar could not launch the browser for member {member_id}"
            );
            sync_error("BROWSER_LAUNCH_FAILED")
        }
        other => {
            tracing::error!("revolut-auth sidecar /sync failed ({other})");
            sync_error(GENERIC_FAILURE)
        }
    }
}

/// Polls the sidecar's phase every two seconds and forwards it to the member's progress; a failed
/// poll is skipped, and a member with no job registered ignores it.
#[expect(
    clippy::infinite_loop,
    reason = "`Poller` aborts the task when the sync ends"
)]
async fn poll_progress(state: AppState, http: SidecarHttp, member_id: i64) {
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + POLL_DELAY, POLL_PERIOD);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let path = format!("/progress/{member_id}");
    loop {
        ticks.tick().await;
        let Ok(response) = http
            .send::<Value>(Method::GET, &path, None, POLL_TIMEOUT)
            .await
        else {
            continue;
        };
        if !response.is_success() {
            continue;
        }
        let Ok(progress) = response.json::<ProgressAnswer>() else {
            continue;
        };
        let Some(phase) = progress.phase else {
            continue;
        };
        state.connectors.seams.revolut_progress.phase(
            member_id,
            PhaseUpdate {
                phase,
                remaining_seconds: progress.remaining_seconds,
                elapsed_seconds: progress.elapsed_seconds,
                accounts_found: progress.accounts_found,
            },
        );
    }
}

/// The sidecar's `GET /progress/{member}`; the fields it leaves out are not known at that phase.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProgressAnswer {
    phase: Option<String>,
    remaining_seconds: Option<i32>,
    elapsed_seconds: Option<i32>,
    accounts_found: Option<i32>,
}

/// The sidecar's `POST /sync` (`SnapshotPayload` in its `main.py`).
#[derive(Deserialize)]
struct Snapshot {
    accounts: Vec<AccountAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountAnswer {
    #[serde(deserialize_with = "text")]
    external_id: Option<String>,
    #[serde(deserialize_with = "text")]
    name: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, deserialize_with = "text")]
    iban: Option<String>,
    #[serde(default, deserialize_with = "option_figure")]
    balance: Option<Decimal>,
    #[serde(deserialize_with = "text")]
    currency: Option<String>,
    #[serde(default, deserialize_with = "text")]
    parent_external_id: Option<String>,
    transactions: Vec<TransactionAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TransactionAnswer {
    #[serde(deserialize_with = "text")]
    external_id: Option<String>,
    date: String,
    #[serde(default, deserialize_with = "text")]
    description: Option<String>,
    #[serde(deserialize_with = "figure")]
    amount: Decimal,
    #[serde(default, deserialize_with = "text")]
    counterparty: Option<String>,
    kind: Option<String>,
    /// Null for the pocket's own.
    #[serde(default, deserialize_with = "text")]
    currency: Option<String>,
}

fn format_changed(what: &str) -> JobError {
    tracing::error!("revolut-auth sidecar /sync cannot be read: {what}");
    coded("UPSTREAM_FORMAT_CHANGED")
}

fn parse_accounts(body: &[u8]) -> Result<Vec<RevolutAccountData>, JobError> {
    let snapshot: Snapshot =
        serde_json::from_slice(body).map_err(|e| format_changed(&decode_failure(&e)))?;
    let mut accounts = Vec::new();
    for account in snapshot.accounts {
        let mut txns = Vec::new();
        for tx in account.transactions {
            let date = ISO_DATE
                .is_match(&tx.date)
                .then(|| NaiveDate::parse_from_str(&tx.date, "%Y-%m-%d").ok())
                .flatten()
                .ok_or_else(|| format_changed("a transaction without a valid date"))?;
            txns.push(RevolutTxn {
                external_id: tx.external_id,
                date,
                description: tx.description,
                amount: tx.amount,
                counterparty: tx.counterparty,
                kind: tx.kind.and_then(|k| category_kind(&k)),
                currency: tx.currency,
            });
        }
        accounts.push(RevolutAccountData {
            external_id: account.external_id,
            name: account.name,
            account_type: if account.kind == "SAVINGS" {
                AccountType::Savings
            } else {
                AccountType::Checking
            },
            iban: account.iban,
            balance: account.balance,
            currency: account
                .currency
                .ok_or_else(|| format_changed("an account without a currency"))?,
            parent_external_id: account.parent_external_id,
            txns,
        });
    }
    Ok(accounts)
}

/// A label or an id: Revolut's own type goes through the sidecar, so a number is read as its text.
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Null => None,
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(_) | Value::Object(_) => {
            return Err(D::Error::custom("a label is not a text"));
        }
    })
}

/// An amount as Jackson read it: an integer exactly, a fraction through a double (BigDecimal.valueOf
/// drops trailing zeros but keeps one fraction digit).
fn figure<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Decimal, D::Error> {
    parse_number(&Number::deserialize(deserializer)?)
}

/// Optional variant of [`figure`]: null or omitted becomes None, anything else must be a number.
fn option_figure<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Decimal>, D::Error> {
    Option::<Number>::deserialize(deserializer)?
        .as_ref()
        .map(parse_number::<D::Error>)
        .transpose()
}

fn parse_number<E: serde::de::Error>(number: &Number) -> Result<Decimal, E> {
    let text = number.to_string();
    let value =
        read_decimal::from_text(&text).ok_or_else(|| E::custom("an amount is out of range"))?;
    if !text.contains(['.', 'e', 'E']) {
        return Ok(value);
    }
    let mut value = value.normalize();
    if value.scale() == 0 {
        value.rescale(1);
    }
    Ok(value)
}

/// CategoryKind.valueOf of the trimmed, upper-cased name; None for anything else.
fn category_kind(value: &str) -> Option<CategoryKind> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    CategoryKind::from_str(&value.to_uppercase()).ok()
}
