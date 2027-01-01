//! TradeRepublicSyncService: the login, the session status, the queued import of the portfolio
//! and of TR's activity export, and the write over the member's accounts.

use std::collections::{BTreeMap, HashMap};

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, Months, NaiveDate, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Serialize;
use std::sync::LazyLock;

use super::adapter::{
    self, EXTERNAL_ID_CASH, EXTERNAL_ID_CRYPTO, EXTERNAL_ID_PEA, EXTERNAL_ID_SECURITIES,
    TrAccountData,
};
use super::csv;
use super::history;
use crate::AppState;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    JobResult, SidecarSession, SidecarSyncStatus, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::ledger::holding_dedup::{HoldingAgg, vwap_merge};
use crate::ledger::instrument::TickerResult;
use crate::ledger::model::{Account, AccountType, HoldingDraft, normalize_isin};
use crate::ledger::prices::PriceNeeds;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::java_trim;
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members, transactions};

const BANK: SidecarBank = SidecarBank::TradeRepublic;
pub const PROVIDER: &str = BANK.spec().provider;
const FIRST_IMPORT_YEARS: u32 = 3;
const OVERLAP_DAYS: u64 = 14;
/// The longest window tr-auth's /transactions accepts (EXPORT_MAX_DAYS there).
const EXPORT_MAX_DAYS: u64 = 1830;

static INTERNATIONAL_PHONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\+[0-9]{6,15}$").expect("regex"));
static PHONE_SEPARATORS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t\n\x0B\x0C\r.\-()]").expect("regex"));

/// SessionStatusResponse of Trade Republic: no expiry, the masked phone instead.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusResponse {
    pub is_active: bool,
    pub sync_status: SidecarSyncStatus,
    pub last_sync_started_at: Option<DateTime<Utc>>,
    pub last_sync_completed_at: Option<DateTime<Utc>>,
    pub last_successful_sync_at: Option<DateTime<Utc>>,
    pub last_sync_error: Option<SidecarErrorCode>,
    pub masked_phone: Option<String>,
    /// When the member's login stored this session. A sync never moves it.
    pub connected_at: Option<DateTime<Utc>>,
}

impl SessionStatusResponse {
    fn inactive() -> Self {
        Self {
            is_active: false,
            sync_status: SidecarSyncStatus::Idle,
            last_sync_started_at: None,
            last_sync_completed_at: None,
            last_successful_sync_at: None,
            last_sync_error: None,
            masked_phone: None,
            connected_at: None,
        }
    }
}

/// `confirmInApp`: the member confirms the login in the Trade Republic app and `auth/complete`
/// stays open until they do. `otp`: Trade Republic texted a 4-digit code the member types.
/// `authenticator`: the member types the 6-digit code of their authenticator (TOTP) app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrAuthFlow {
    ConfirmInApp,
    Otp,
    Authenticator,
}

impl TrAuthFlow {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "confirmInApp" => Some(Self::ConfirmInApp),
            "otp" => Some(Self::Otp),
            "authenticator" => Some(Self::Authenticator),
            _ => None,
        }
    }
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthInitResponse {
    pub process_id: String,
    /// Absent when the sidecar names one this version does not know: a code is then asked for.
    pub flow: Option<TrAuthFlow>,
    /// How long the member has to confirm in the app.
    pub countdown_in_seconds: Option<i32>,
    /// On the clock of `connected_at`: a page whose `complete` answer is lost tells by it the
    /// session this login stored from an older one, which stays active until then (#1476).
    pub started_at: DateTime<Utc>,
}

/// What a sync fetched: the accounts, their resolved tickers (so the commit makes no network
/// call), and TR's CSV export of the activity (None when it was not fetched).
pub struct Prepared {
    accounts: Vec<TrAccountData>,
    default_complete: bool,
    cash_failed: bool,
    tickers: HashMap<String, TickerResult>,
    csv: Option<String>,
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, false)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Prepared;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Prepared> {
        let session = adapter::open_session(state, &job.plain_state).await?;
        let token = session.session_token.clone().unwrap_or_default();
        let portfolio = adapter::fetch_accounts(state, &token, session.claims.as_ref()).await?;
        // OpenFIGI can take seconds per ISIN: resolved here, outside the commit.
        let mut tickers = HashMap::new();
        for data in &portfolio.accounts {
            for position in &data.positions {
                if !tickers.contains_key(&position.isin) {
                    let resolved = state.market.openfigi().resolve(&position.isin).await;
                    tickers.insert(position.isin.clone(), resolved);
                }
            }
        }
        let csv = fetch_transactions_csv(state, job).await?;
        Ok(Prepared {
            accounts: portfolio.accounts,
            default_complete: portfolio.default_complete,
            cash_failed: portfolio.cash_failed,
            tickers,
            csv,
        })
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        let mut pea_persisted = false;
        for data in &prepared.accounts {
            let saved = upsert_account(
                state,
                conn,
                data,
                job.member_id,
                Some(&prepared.tickers),
                synced_at,
            )
            .await?;
            if data.external_id == EXTERNAL_ID_PEA && saved.is_some() {
                pea_persisted = true;
            }
        }
        if pea_persisted {
            zero_legacy_duplicate_pea_accounts(state, conn, job.member_id, synced_at).await?;
        }
        // Native crypto lives in the default portfolio: when every default sub-account answered
        // cleanly with none left, an existing TR Crypto is cleared, but an empty one is never created.
        let crypto_returned = prepared
            .accounts
            .iter()
            .any(|a| a.external_id == EXTERNAL_ID_CRYPTO);
        if prepared.default_complete
            && !crypto_returned
            && let Some(existing) = accounts::find_by_external_id_and_member(
                &mut *conn,
                EXTERNAL_ID_CRYPTO,
                job.member_id,
            )
            .await?
        {
            let cleared = TrAccountData {
                external_id: EXTERNAL_ID_CRYPTO.to_owned(),
                name: existing.name.clone(),
                account_type: AccountType::Crypto,
                balance_eur: Decimal::ZERO,
                positions: Vec::new(),
                cash_eur: None,
                cash_read_failed: false,
            };
            upsert_account(
                state,
                conn,
                &cleared,
                job.member_id,
                Some(&prepared.tickers),
                synced_at,
            )
            .await?;
        }
        // General cash account (`tr_cash`): when `availableCash` fails, keep the previous balance
        // and `last_synced_at` intact (no phantom loss, true age preserved). One transient failure
        // stays quiet; repeated failures mark `balance_stale`.
        if prepared.cash_failed
            && let Some(mut cash) = accounts::find_by_external_id_and_member(
                &mut *conn,
                EXTERNAL_ID_CASH,
                job.member_id,
            )
            .await?
            && !accounts::kept_by_hand(&cash, PROVIDER)
        {
            cash.cash_sync_failures = cash.cash_sync_failures.saturating_add(1);
            if cash.cash_sync_failures >= Account::CASH_STALE_FAILURE_THRESHOLD {
                cash.balance_stale = true;
            }
            accounts::update(&mut *conn, &cash, synced_at).await?;
        }
        Ok(())
    }

    /// In its own transaction: a row the importer cannot write rolls back the transactions only,
    /// never the balances and holdings just synced.
    async fn after_commit(&self, state: &AppState, job: &SyncJob, prepared: &Prepared) {
        let Some(csv) = &prepared.csv else {
            return;
        };
        let outcome = async {
            // The network calls come before the write transaction.
            let tickers = csv::resolve_tickers(state, job.member_id, csv).await?;
            let mut tx = state.db.begin().await?;
            let result =
                csv::import_transactions(state, &mut tx.as_handle(), csv, job.member_id, &tickers)
                    .await?;
            tx.commit().await?;
            Ok::<_, AppError>(result)
        }
        .await;
        match outcome {
            Ok(result) => {
                tracing::info!(
                    "Trade Republic transactions imported (member={}; tx={}; skipped={}; nonEur={})",
                    job.member_id,
                    result.inserted,
                    result.skipped,
                    // allowed(private-log): a number of rows.
                    result.non_eur
                );
                // Only a ledger as recent as the holdings can be replayed.
                history::draw(state, job.member_id).await;
            }
            Err(e) => tracing::warn!(
                "Trade Republic transactions import failed (member={}; type={})",
                job.member_id,
                kind(&e)
            ),
        }
    }

    fn price_needs(&self, prepared: &Prepared) -> PriceNeeds {
        let mut needs = PriceNeeds::default();
        for account in &prepared.accounts {
            needs.account(account.account_type, "EUR", None, [""; 0]);
            for position in &account.positions {
                let ticker = prepared
                    .tickers
                    .get(&position.isin)
                    .map_or("", |resolved| resolved.ticker.as_str());
                needs.line(account.account_type, ticker, Some(&position.isin));
            }
        }
        needs
    }

    fn describe(&self, prepared: &Prepared) -> String {
        format!(
            "accounts={}{}",
            prepared.accounts.len(),
            if prepared.csv.is_some() {
                "; transactions=fetched"
            } else {
                ""
            }
        )
    }
}

fn kind(error: &AppError) -> &'static str {
    match error {
        AppError::Db(_) => "DataAccessException",
        AppError::Coded { .. } | AppError::Status { .. } => "SyncException",
        _ => "RuntimeException",
    }
}

/// The export since the last import, or None when the sidecar cannot render it: the balances are
/// worth syncing without the history. An expired session still fails the sync.
async fn fetch_transactions_csv(state: &AppState, job: &SyncJob) -> JobResult<Option<String>> {
    let today = state
        .clock
        .now()
        .with_timezone(&chrono_tz::Europe::Paris)
        .date_naive();
    let Ok(start) = transactions_window_start(state, job.member_id, today).await else {
        tracing::warn!(
            "Trade Republic transactions export unavailable (member={}; type=DataAccessException)",
            job.member_id
        );
        return Ok(None);
    };
    match adapter::fetch_transactions_csv(state, &job.plain_state, start, today).await {
        Ok(csv) => Ok(Some(csv)),
        Err(e) if e.code() == Some(SidecarErrorCode::SessionExpired.as_str()) => Err(e.into()),
        Err(e) => {
            tracing::warn!(
                "Trade Republic transactions export unavailable (member={}; code={})",
                job.member_id,
                e.code().unwrap_or("null")
            );
            Ok(None)
        }
    }
}

/// The newest imported TR Cash entry minus a safety overlap, three years back for a first import,
/// or the oldest investment leg without a quantity when that is earlier; never further back than
/// one export reaches. A TR Cash the member keeps by hand receives no entry any more: the newest
/// one of all their Trade Republic accounts then stands for it.
async fn transactions_window_start(
    state: &AppState,
    member_id: i64,
    today: NaiveDate,
) -> crate::db::Result<NaiveDate> {
    let member_accounts = accounts::find_all_by_member(&state.db, member_id).await?;
    let of_provider = |a: &&Account| a.provider.as_deref() == Some(PROVIDER);
    // Found by its id: the conversion can change the provider too.
    let cash_kept_by_hand = member_accounts.iter().find(|a| {
        a.external_account_id.as_deref() == Some(EXTERNAL_ID_CASH) && a.is_kept_by_hand()
    });
    let read: Vec<&Account> = match cash_kept_by_hand {
        Some(cash) => member_accounts
            .iter()
            .filter(of_provider)
            .chain([cash])
            .collect(),
        None => member_accounts
            .iter()
            .filter(of_provider)
            .find(|a| a.account_type == AccountType::Checking)
            .into_iter()
            .collect(),
    };
    let mut latest = None;
    for account in read {
        latest = latest.max(transactions::latest_synced_date(&state.db, account.id).await?);
    }
    let investments: Vec<i64> = member_accounts
        .iter()
        .filter(of_provider)
        .filter(|a| !a.is_kept_by_hand())
        .map(|a| a.id)
        .collect();
    let incomplete = transactions::oldest_leg_without_quantity(&state.db, &investments).await?;
    let start = match latest {
        Some(latest) => latest - chrono::Days::new(OVERLAP_DAYS),
        None => today
            .checked_sub_months(Months::new(12 * FIRST_IMPORT_YEARS))
            .unwrap_or(today),
    };
    // Trades stored before their shares were read: ask for them again so they get completed.
    let start = incomplete.map_or(start, |leg| start.min(leg));
    let oldest = today - chrono::Days::new(EXPORT_MAX_DAYS);
    Ok(start.max(oldest))
}

pub async fn initiate_auth(
    state: &AppState,
    phone_number: &str,
    pin: &str,
    member_id: i64,
) -> AppResult<AuthInitResponse> {
    let sign_in = template().sign_in(state, member_id);
    let result = adapter::initiate_auth(state, phone_number, pin).await?;
    template().wait_for_code(state, member_id, result.process_id.as_deref(), sign_in);
    Ok(AuthInitResponse {
        process_id: result.process_id.unwrap_or_default(),
        flow: result.flow.as_deref().and_then(TrAuthFlow::parse),
        countdown_in_seconds: result.countdown_in_seconds,
        started_at: state.clock.now(),
    })
}

/// The phone kept in the member's stored session (active or not), for a PIN-only reconnect.
pub async fn stored_phone(state: &AppState, member_id: i64) -> AppResult<Option<String>> {
    Ok(template()
        .find(state, member_id)
        .await?
        .and_then(|s| phone_of(state, &s)))
}

/// Waits for the second factor, stores the session and queues the first import. A disconnect since
/// `initiate_auth` wins over the login, also during the (up to two minutes) wait.
pub async fn complete_auth(
    state: &AppState,
    process_id: &str,
    tan: Option<&str>,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    let runtime = &state.connectors.trade_republic;
    let template = template();
    let sign_in = template.resume_sign_in(state, member_id, process_id);
    let plain_state = adapter::complete_auth(state, process_id, tan).await?;
    let job = {
        let _guard = runtime.session_write.lock().await;
        let removals = &state.connectors.removals;
        if removals.removed_since(sign_in, BANK.as_str(), member_id) {
            return Err(error(
                SidecarErrorCode::AuthAttemptExpired,
                "The Trade Republic connection was removed during the login",
            )
            .into());
        }
        let mut tx = state.db.begin().await?;
        let job = template
            .insert_queued(state, &mut tx.as_handle(), member_id, plain_state, |_| {
                Ok(())
            })
            .await?;
        // The member re-authenticated on purpose: their deleted TR accounts come back, so the
        // first sync updates rather than skips them — except legacy duplicate `tr_pea_<n>` rows
        // (n >= 2) that are now consolidated into `tr_pea`.
        accounts::restore_soft_deleted_by_provider_excluding(
            &mut tx.as_handle(),
            member_id,
            PROVIDER,
            is_legacy_duplicate_pea_id,
        )
        .await?;
        tx.commit().await?;
        job
    };
    let status = get_status(state, member_id).await?;
    template.submit(state, job)?;
    tracing::info!("Trade Republic session stored for member {member_id}, import queued");
    Ok(status)
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    let session = template().queue(state, member_id).await?;
    Ok(to_status(state, &session))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(SessionStatusResponse::inactive, |s| to_status(state, &s)))
}

/// Whether a stored session was there to delete.
pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<bool> {
    let runtime = &state.connectors.trade_republic;
    let removed = {
        let _guard = runtime.session_write.lock().await;
        template().clear(state, member_id).await?
    };
    tracing::info!("Trade Republic session cleared for member {member_id}");
    Ok(removed)
}

/// Persisted in-flight syncs cannot survive a restart: they become retryable failures.
pub async fn recover_interrupted_syncs(state: &AppState) -> crate::db::Result<u64> {
    template().recover_interrupted(state).await
}

/// The daily scheduler's entry.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

fn to_status(state: &AppState, session: &SidecarSession) -> SessionStatusResponse {
    SessionStatusResponse {
        is_active: session.active,
        sync_status: session.sync_status,
        last_sync_started_at: session.last_sync_started_at,
        last_sync_completed_at: session.last_sync_completed_at,
        last_successful_sync_at: session.last_successful_sync_at,
        last_sync_error: session.last_sync_error,
        masked_phone: mask_phone(phone_of(state, session).as_deref()),
        connected_at: Some(session.created_at),
    }
}

/// The phone in the session's decrypted state; None when absent, unreadable or not JSON. Never
/// logged.
fn phone_of(state: &AppState, session: &SidecarSession) -> Option<String> {
    let plain = state.crypto.decrypt(&session.session_state).ok()?;
    let root: serde_json::Value = serde_json::from_str(&plain).ok()?;
    let phone = root.get("phone")?.as_str()?;
    let trimmed = java_trim(phone);
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Keeps the country prefix and the last two digits: +33612345699 becomes +33 * ** ** ** 99.
/// Separators are ignored; None for anything that is not an international number.
pub fn mask_phone(phone: Option<&str>) -> Option<String> {
    let phone = PHONE_SEPARATORS.replace_all(phone?, "").into_owned();
    if !INTERNATIONAL_PHONE.is_match(&phone) {
        return None;
    }
    let (prefix, national) = phone.split_at_checked(3)?;
    let shown = national.len().checked_sub(2).filter(|n| *n > 0)?;
    let last = national.get(shown..)?;
    let mut grouped = "*".repeat(shown % 2);
    for _ in 0..shown / 2 {
        if !grouped.is_empty() {
            grouped.push(' ');
        }
        grouped.push_str("**");
    }
    if !grouped.is_empty() {
        grouped.push(' ');
    }
    grouped.push_str(last);
    Some(format!("{prefix} {grouped}"))
}

fn color_for(account_type: AccountType) -> &'static str {
    match account_type {
        AccountType::Pea => "#10b981",
        AccountType::CompteTitres => "#3b82f6",
        AccountType::Crypto => "#f59e0b",
        AccountType::Savings => "#8b5cf6",
        _ => "#6366f1",
    }
}

/// Upserts one TR account. `tickers` is the resolved ticker of every position's ISIN, or None
/// for a CSV import that keeps the account's holdings as they are. None when skipped.
pub async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &TrAccountData,
    member_id: i64,
    tickers: Option<&HashMap<String, TickerResult>>,
    now: DateTime<Utc>,
) -> AppResult<Option<Account>> {
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &data.external_id, member_id).await?;
    if existing.is_none()
        && accounts::exists_soft_deleted_by_external_id(&mut *conn, &data.external_id, member_id)
            .await?
    {
        tracing::info!(
            "TR: skipping resurrection of soft-deleted account externalId={} member={member_id}",
            data.external_id
        );
        return Ok(None);
    }
    // No brand-new empty TR Titres for a member holding only crypto, a PEA or cash.
    if existing.is_none()
        && tickers.is_some()
        && data.external_id == EXTERNAL_ID_SECURITIES
        && data.positions.is_empty()
        && data.balance_eur.is_zero()
        && data.cash_eur.is_none()
    {
        tracing::info!("TR: skipping creation of empty TR Titres account for member {member_id}");
        return Ok(None);
    }
    // An unknown pocket keeps its last known cash, in the total as in `cash_balance`: the positions
    // alone would draw a loss that never happened.
    let kept_cash = existing.as_ref().and_then(|account| {
        let unread = data.account_type == AccountType::Pea && data.cash_eur.is_none();
        account.cash_balance.filter(|_| unread && tickers.is_some())
    });
    let kept_values = match (&existing, tickers) {
        (Some(account), Some(tickers)) => kept_values(conn, account.id, data, tickers).await?,
        _ => HashMap::new(),
    };
    let balance = kept_cash.map_or(data.balance_eur, |cash| data.balance_eur + cash)
        + kept_values.values().sum::<Decimal>();
    let account = match existing {
        Some(account) if accounts::kept_by_hand(&account, PROVIDER) => return Ok(None),
        Some(mut account) => {
            account.current_balance = balance;
            account.balance_stale = false;
            if data.external_id == EXTERNAL_ID_CASH {
                account.cash_sync_failures = 0;
            }
            // Null means the pocket is unknown this time: the last known one stays, its timestamp
            // stays at the last successful read, and consecutive failures are counted.
            if data.cash_eur.is_some() {
                account.cash_balance = data.cash_eur;
                account.cash_synced_at = Some(now);
                account.cash_sync_failures = 0;
            } else if data.cash_read_failed && tickers.is_some() {
                if account.cash_synced_at.is_none() && account.cash_balance.is_some() {
                    account.cash_synced_at = account.last_synced_at;
                }
                account.cash_sync_failures = account.cash_sync_failures.saturating_add(1);
            }
            account.last_synced_at = Some(now);
            accounts::update(&mut *conn, &account, now).await?
        }
        None => {
            if members::find_by_id(&mut *conn, member_id).await?.is_none() {
                return Err(AppError::NotFound("Family member not found".to_owned()));
            }
            let mut draft = NewAccount::new(member_id, data.name.clone(), data.account_type);
            draft.provider = Some(PROVIDER.to_owned());
            draft.current_balance = balance;
            draft.cash_balance = data.cash_eur;
            draft.cash_synced_at = data.cash_eur.map(|_| now);
            draft.cash_sync_failures = i32::from(data.cash_read_failed && tickers.is_some());
            draft.last_synced_at = Some(now);
            draft.external_account_id = Some(data.external_id.clone());
            draft.is_manual = false;
            draft.color = color_for(data.account_type).to_owned();
            accounts::insert(&mut *conn, &draft, now).await?
        }
    };
    // As the saved entity Java answers with: the figures as given, not re-read at the column's scale.
    let mut account = account;
    account.current_balance = balance;
    if data.cash_eur.is_some() {
        account.cash_balance = data.cash_eur;
    }
    // The snapshot comes after the holdings are replaced: its invested amount is read from them.
    if let Some(tickers) = tickers {
        holdings::delete_by_account(&mut *conn, account.id).await?;
        write_holdings(conn, &account, data, tickers, &kept_values, now).await?;
    }
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today: state.clock.today(),
        now,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, balance, ctx.today).await?;
    Ok(Some(account))
}

/// By ISIN, what the positions that came with neither a price nor a buy-in are worth at the value per
/// share stored by the last sync: the total would otherwise lose them. Stored again with the line, so
/// that the next sync finds it too; the line's price stays empty.
async fn kept_values(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    data: &TrAccountData,
    tickers: &HashMap<String, TickerResult>,
) -> AppResult<HashMap<String, Decimal>> {
    let mut kept = HashMap::new();
    if data
        .positions
        .iter()
        .all(|p| provider_value_eur(p).is_some())
    {
        return Ok(kept);
    }
    let stored = holdings::find_by_account(&mut *conn, account_id).await?;
    for position in &data.positions {
        if provider_value_eur(position).is_some() {
            continue;
        }
        let ticker = tickers
            .get(&position.isin)
            .map_or(position.isin.as_str(), |resolved| resolved.ticker.as_str());
        let per_share = stored
            .iter()
            .find(|line| line.ticker == ticker)
            .and_then(|line| line.provider_value_eur?.checked_div(line.quantity));
        if let Some(per_share) = per_share {
            let value = set_scale(per_share * position.quantity, 2, HALF_UP);
            kept.insert(position.isin.clone(), value);
        }
    }
    Ok(kept)
}

/// The positions merged by ticker (VWAP), each with the broker's value at cents per position.
async fn write_holdings(
    conn: &mut DbHandle<'_>,
    account: &Account,
    data: &TrAccountData,
    tickers: &HashMap<String, TickerResult>,
    kept_values: &HashMap<String, Decimal>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if data.positions.is_empty() {
        return Ok(());
    }
    let mut deduped: Vec<(String, HoldingAgg)> = Vec::new();
    let mut provider_values: HashMap<String, Decimal> = HashMap::new();
    let mut incomplete: Vec<String> = Vec::new();
    let mut isin_by_ticker = BTreeMap::new();
    for position in &data.positions {
        let resolved = tickers
            .get(&position.isin)
            .cloned()
            .unwrap_or(TickerResult {
                ticker: position.isin.clone(),
                name: None,
            });
        let ticker = resolved.ticker;
        if account.account_type != AccountType::Crypto
            && let Some(isin) = normalize_isin(Some(&position.isin))
        {
            isin_by_ticker.entry(ticker.clone()).or_insert(isin);
        }
        match provider_value_eur(position).or_else(|| kept_values.get(&position.isin).copied()) {
            Some(value) => *provider_values.entry(ticker.clone()).or_default() += value,
            None => incomplete.push(ticker.clone()),
        }
        let agg = HoldingAgg {
            quantity: position.quantity,
            average_buy_in: position.average_buy_in,
            current_price: position.current_price,
            name: resolved.name,
        };
        match deduped.iter_mut().find(|(t, _)| *t == ticker) {
            Some(entry) => {
                // The merge would count an unknown buy-in as free.
                let known = entry.1.average_buy_in.is_some() && agg.average_buy_in.is_some();
                entry.1 = vwap_merge(&entry.1, &agg);
                entry.1.average_buy_in = entry.1.average_buy_in.filter(|_| known);
            }
            None => deduped.push((ticker, agg)),
        }
    }
    holdings::record_ticker_isins(&mut *conn, &isin_by_ticker, now).await;
    for (ticker, agg) in deduped {
        // vwap_merge can net two positions to exactly zero: a flat position, not a holding.
        if agg.quantity.is_zero() {
            continue;
        }
        let provider_value_eur = if incomplete.contains(&ticker) {
            None
        } else {
            provider_values
                .get(&ticker)
                .map(|v| set_scale(*v, 8, HALF_UP))
        };
        let isin = (account.account_type != AccountType::Crypto)
            .then(|| isin_by_ticker.get(&ticker).cloned())
            .flatten();
        let draft = HoldingDraft {
            isin,
            ticker,
            name: agg.name,
            quantity: agg.quantity,
            average_buy_in: agg.average_buy_in,
            current_price: agg.current_price,
            quote_currency: Some("EUR".to_owned()),
            provider_value_eur,
            last_synced_at: Some(now),
            ..HoldingDraft::default()
        };
        holdings::insert(&mut *conn, account.id, &draft, now).await?;
    }
    Ok(())
}

/// Matches legacy duplicate PEA external IDs (`tr_pea_<n>`, n >= 2 written without leading
/// zeros, as `next_unique_identity` formats it) created before `tax_wrapper_fr` entries were consolidated into `tr_pea`.
fn is_legacy_duplicate_pea_id(external_id: &str) -> bool {
    let Some(suffix) = external_id.strip_prefix("tr_pea_") else {
        return false;
    };
    !suffix.is_empty()
        && !suffix.starts_with('0')
        && suffix.bytes().all(|b| b.is_ascii_digit())
        && suffix.parse::<u64>().is_ok_and(|n| n >= 2)
}

/// Zeroes active legacy duplicate PEA accounts (`tr_pea_2`, `tr_pea_3`, ...) once `tr_pea` has
/// been persisted, so affected members do not double-count their PEA while preserving past
/// snapshots, transactions, goal links, and ownership shares.
async fn zero_legacy_duplicate_pea_accounts(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> AppResult<()> {
    // A concurrent manual takeover must be visible before deleting holdings. Avoid
    // locking cleared accounts while sync owns the session that deletion may need.
    let candidates =
        accounts::find_nonempty_synced_accounts(&mut *conn, member_id, "tr_pea_", AccountType::Pea)
            .await?;
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today: state.clock.today(),
        now: synced_at,
    };
    for account in candidates {
        let Some(external_id) = account.external_account_id.as_deref() else {
            continue;
        };
        if !is_legacy_duplicate_pea_id(external_id) {
            continue;
        }
        tracing::info!(
            "TR: zeroing legacy duplicate PEA account id={} member={member_id}",
            account.id
        );
        holdings::delete_by_account(&mut *conn, account.id).await?;
        let mut zeroed = account;
        zeroed.current_balance = Decimal::ZERO;
        zeroed.cash_balance = None;
        zeroed.cash_synced_at = None;
        zeroed.cash_sync_failures = 0;
        zeroed.last_synced_at = Some(synced_at);
        let mut saved = accounts::update(&mut *conn, &zeroed, synced_at).await?;
        saved.current_balance = Decimal::ZERO;
        saved.cash_balance = None;
        valuation::upsert_snapshot(&mut *conn, &ctx, &saved, Decimal::ZERO, ctx.today).await?;
    }
    Ok(())
}

/// The adapter's own rounding of each position to cents, so the stored value matches the total.
fn provider_value_eur(position: &adapter::TrPosition) -> Option<Decimal> {
    let price = match position.current_price {
        Some(price) if price > Decimal::ZERO => price,
        _ => position.average_buy_in?,
    };
    (price > Decimal::ZERO).then(|| set_scale(price * position.quantity, 2, HALF_UP))
}
