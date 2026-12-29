//! Cross-track seam wiring: connects every domain's narrow seam traits to the real owning
//! implementations at AppState construction time so zero 501 NOT_IMPLEMENTED seams remain.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock, Weak};

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde_json::Value;

use crate::accounts::analysis::etf_sources;
use crate::accounts::seams::{
    BankLogos as AccountBankLogos, ConnectionKind, ConnectionRef, ConnectionRemoval,
    DashboardGoals, PropertyValuer, RemovalLock, RemovedConnection,
};

use crate::connectors;
use crate::connectors::corum::scpi_funds::RecordedScpiFunds;
use crate::connectors::seams::{
    AccountResponses as ConnectorAccountResponses, BankLogos as ConnectorBankLogos,
    SavingsAutoConfig, ScpiFundOutcome as ConnectorScpiOutcome, ScpiFunds as ConnectorScpiFunds,
    ScpiProvider as ConnectorScpiProvider, SyncedFund as ConnectorSyncedFund,
};
use crate::connectors::sidecar::session;
use crate::error::{AppError, AppResult};
use crate::ledger::model::{Account, AccountType};
use crate::ledger::prices::PriceRead;
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult};
use crate::sync::enable_banking::hooks::{
    AccountResponses as EbAccountResponses, RecurringDetection,
};
use crate::sync::exchanges::seams::AccountResponder as ExchangeAccountResponder;
use crate::sync::ibkr::seams::AccountResponses as IbkrAccountResponses;
use crate::sync::louve::scpi::{
    DistributionFrequency as LouveDistFreq, Outcome as LouveScpiOutcome, ScpiFunds as LouveScpi,
    SyncedFund as LouveSyncedFund, UnsupportedFund as LouveUnsupportedFund,
};
use crate::sync::member_sync::SidecarSources;
use crate::sync::simplefin::AccountResponses as SimplefinAccountResponses;
use crate::sync::wise::AccountView as WiseAccountView;
use crate::wealth::history::{
    AccountPoint as WealthAccountPoint, HistorySource, NetWorthPoint as WealthNetWorthPoint,
};
use crate::wealth::savings::AccountResponses as WealthAccountResponses;
use crate::wealth::savings::model::{
    RateBasis, RegulatedRates, SavingsConfig, SavingsProduct, insert_if_absent,
};
use crate::wealth::scpi::Provider as WealthScpiProvider;
use crate::wealth::scpi::reconciler::{
    Outcome as WealthScpiOutcome, SyncedFund as WealthSyncedFund,
    UnsupportedFund as WealthUnsupportedFund,
};
use crate::{AppState, Inner};

/// Weak back-reference to `AppState` for seam traits whose signatures do not pass `&AppState`.
/// Populated once right after `Arc::new(inner)` so no reference cycle is ever created.
#[derive(Clone, Default)]
pub(crate) struct StateRef(Arc<OnceLock<Weak<Inner>>>);

impl StateRef {
    pub(crate) fn set(&self, state: &AppState) {
        let _ = self.0.set(state.downgrade());
    }

    fn get(&self) -> Option<AppState> {
        self.0.get().and_then(AppState::upgrade)
    }
}

/// Wires every cross-track seam on `inner`. Leaves `inner.budget.ai` untouched (owned by `ai`).
pub(crate) fn wire_all(inner: &mut Inner) -> StateRef {
    let state_ref = StateRef::default();

    let account_responses = Arc::new(AccountsToResponse);
    let bank_logos = Arc::new(EnableBankingLogos(state_ref.clone()));

    // 1. Track T2 (accounts + analysis)
    inner.accounts.goals = Arc::new(WealthDashboardGoals);
    inner.accounts.bank_logos = bank_logos.clone();
    inner.accounts.connections = Arc::new(SyncConnectionRemoval(state_ref.clone()));
    inner.accounts.property_valuation = Arc::new(WealthPropertyValuer);
    inner.accounts.analysis.etf_compositions = etf_sources::providers(&inner.market);

    // 2. Track T4 (wealth)
    inner
        .wealth
        .savings
        .wire_account_responses(account_responses.clone());
    inner.wealth.history = Arc::new(AccountsHistorySource);

    // 3. Track T5 (sync)
    inner.sync.set_sidecars(Arc::new(ConnectorSidecars));
    inner.sync.enable_banking.recurring = Arc::new(BudgetRecurringDetection);
    inner.sync.enable_banking.accounts = account_responses.clone();
    inner.sync.exchanges.accounts = account_responses.clone();
    inner.sync.ibkr.account_responses = account_responses.clone();
    inner.sync.simplefin.accounts = account_responses.clone();
    inner.sync.wise.accounts = account_responses.clone();
    inner.sync.louve.scpi = Arc::new(WealthLouveScpi);

    // 4. Track T6 (connectors)
    inner.connectors.seams.scpi_funds = Arc::new(WealthConnectorScpi);
    inner.connectors.seams.savings = Arc::new(WealthSavingsAutoConfig);
    inner.connectors.seams.accounts = account_responses;
    inner.connectors.seams.bank_logos = bank_logos;

    state_ref
}

// ---------------------------------------------------------------------------
// Shared AccountService.toResponse adapter (T2 -> T4, T5, T6)
// ---------------------------------------------------------------------------

struct AccountsToResponse;

async fn account_to_json(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> AppResult<Value> {
    let fixed = crate::accounts::scale::fixed(account.clone());
    let response =
        crate::accounts::dto::to_response(conn, prices, &fixed, None, None, today).await?;
    serde_json::to_value(response).map_err(AppError::internal)
}

#[async_trait]
impl WealthAccountResponses for AccountsToResponse {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        account_to_json(
            &mut conn,
            &*state.ledger.prices,
            account,
            state.clock.today(),
        )
        .await
    }

    async fn to_response_on(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }

    async fn to_responses_on(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        accounts: &[Account],
        preloaded_batch: Option<&crate::ledger::valuation::ValuationBatch>,
    ) -> AppResult<std::collections::HashMap<i64, (Value, Option<rust_decimal::Decimal>)>> {
        let responses = crate::accounts::dto::to_responses_batch(
            conn,
            &*state.ledger.prices,
            accounts,
            preloaded_batch,
            state.clock.today(),
        )
        .await?;
        let mut out = std::collections::HashMap::with_capacity(responses.len());
        for (id, response) in responses {
            let live_eur = response.current_balance_eur;
            out.insert(
                id,
                (
                    serde_json::to_value(response).map_err(AppError::internal)?,
                    Some(live_eur),
                ),
            );
        }
        Ok(out)
    }
}

#[async_trait]
impl EbAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }
}

#[async_trait]
impl ExchangeAccountResponder for AccountsToResponse {
    async fn account_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        // Exchange sync returns the freshly written account with its computed balance scale
        // (Hibernate keeps the managed instance rather than re-reading numeric(20,8)).
        let response = crate::accounts::dto::to_response(
            &mut conn,
            &*state.ledger.prices,
            account,
            None,
            None,
            state.clock.today(),
        )
        .await?;
        serde_json::to_value(response).map_err(AppError::internal)
    }
}

#[async_trait]
impl IbkrAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        conn: &mut DbHandle<'_>,
        prices: &dyn PriceRead,
        account: &Account,
        today: NaiveDate,
    ) -> AppResult<Value> {
        account_to_json(conn, prices, account, today).await
    }
}

#[async_trait]
impl SimplefinAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        conn: &mut DbHandle<'_>,
        prices: &dyn PriceRead,
        account: &Account,
        today: NaiveDate,
    ) -> crate::db::Result<Value> {
        match account_to_json(conn, prices, account, today).await {
            Ok(v) => Ok(v),
            Err(other) => Err(crate::db::Error::Other(other.to_string())),
        }
    }
}

#[async_trait]
impl WiseAccountView for AccountsToResponse {
    async fn to_response(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }
}

#[async_trait]
impl ConnectorAccountResponses for AccountsToResponse {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        account_to_json(
            &mut conn,
            &*state.ledger.prices,
            account,
            state.clock.today(),
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// Shared Enable Banking bank logo resolver (T5 -> T2, T6)
// ---------------------------------------------------------------------------

struct EnableBankingLogos(StateRef);

#[async_trait]
impl AccountBankLogos for EnableBankingLogos {
    async fn logo_url(
        &self,
        country: &str,
        institution_id: Option<&str>,
        provider: &str,
    ) -> Option<String> {
        let state = self.0.get()?;
        crate::sync::enable_banking::service::logo_url_or_null(
            &state,
            Some(country),
            institution_id,
            Some(provider),
        )
        .await
    }
}

#[async_trait]
impl ConnectorBankLogos for EnableBankingLogos {
    async fn logo_url(&self, country: &str, institution_name: &str) -> Option<String> {
        let state = self.0.get()?;
        crate::sync::enable_banking::service::logo_url_or_null(
            &state,
            Some(country),
            None,
            Some(institution_name),
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// Track T2 seams (goals, property valuation, connection removal)
// ---------------------------------------------------------------------------

struct WealthDashboardGoals;

#[async_trait]
impl DashboardGoals for WealthDashboardGoals {
    async fn summaries(&self, state: &AppState, member_id: i64) -> AppResult<Vec<Value>> {
        let goals = crate::wealth::goals::dashboard_summaries(state, member_id).await?;
        goals
            .into_iter()
            .map(|g| serde_json::to_value(g).map_err(AppError::internal))
            .collect()
    }

    async fn summaries_preloaded(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        visible_shares: &std::collections::HashMap<i64, Decimal>,
        visible_batch: &crate::ledger::valuation::ValuationBatch,
        visible_ids: &std::collections::HashSet<i64>,
    ) -> AppResult<Vec<Value>> {
        let goals = crate::wealth::goals::dashboard_summaries_preloaded(
            state,
            conn,
            member_id,
            visible_shares,
            visible_batch,
            visible_ids,
        )
        .await?;
        goals
            .into_iter()
            .map(|g| serde_json::to_value(g).map_err(AppError::internal))
            .collect()
    }
}

struct WealthPropertyValuer;

#[async_trait]
impl PropertyValuer for WealthPropertyValuer {
    async fn estimate(
        &self,
        state: &AppState,
        account_id: i64,
        member_id: i64,
    ) -> AppResult<Value> {
        let resp =
            crate::wealth::real_estate::valuation::estimate(state, account_id, member_id).await?;
        serde_json::to_value(resp).map_err(AppError::internal)
    }
}

/// Removes the T5/T6 connection feeding a deleted account inside the account deletion's own
/// transaction so both roll back together.
struct SyncConnectionRemoval(StateRef);

#[async_trait]
impl ConnectionRemoval for SyncConnectionRemoval {
    fn requires_lock(&self, kind: ConnectionKind) -> bool {
        matches!(
            kind,
            ConnectionKind::Bnp
                | ConnectionKind::Cmes
                | ConnectionKind::Cic
                | ConnectionKind::Lbp
                | ConnectionKind::Natixis
                | ConnectionKind::TradeRepublic
        )
    }

    async fn lock_for_removal(&self, kind: ConnectionKind) -> RemovalLock {
        let Some(state) = self.0.get() else {
            return RemovalLock::none();
        };
        use ConnectionKind as K;
        match kind {
            K::Bnp => RemovalLock::new(kind, connectors::bnp::write_lock_owned(&state).await),
            K::Lbp => RemovalLock::new(kind, connectors::lbp::write_lock_owned(&state).await),
            K::Cmes => {
                RemovalLock::new(kind, state.connectors.cmes_logins.write_lock_owned().await)
            }
            K::Cic => RemovalLock::new(kind, state.connectors.cic_logins.write_lock_owned().await),
            K::Natixis => RemovalLock::new(
                kind,
                state.connectors.natixis_logins.write_lock_owned().await,
            ),
            K::TradeRepublic => RemovalLock::new(
                kind,
                state
                    .connectors
                    .trade_republic
                    .session_write_lock_owned()
                    .await,
            ),
            _ => RemovalLock::none(),
        }
    }

    async fn remove(
        &self,
        conn: &mut DbHandle<'_>,
        connection: &ConnectionRef,
        member_id: i64,
        lock: &RemovalLock,
    ) -> AppResult<RemovedConnection> {
        use ConnectionKind as K;
        let state = self
            .0
            .get()
            .ok_or_else(|| AppError::internal("AppState unavailable during connection removal"))?;
        let removed = match connection.kind {
            K::Wallet => {
                let Ok(wallet_id) = connection.discriminator.parse::<i64>() else {
                    return Ok(RemovedConnection::simple(false));
                };
                let exists: bool = crate::db::query_scalar(crate::db::sql!(
                    "SELECT EXISTS(SELECT 1 FROM wallet_address WHERE id = ?1 AND member_id = ?2)"
                ))
                .bind(wallet_id)
                .bind(member_id)
                .fetch_one(&mut *conn)
                .await?;
                if !exists {
                    return Ok(RemovedConnection::simple(false));
                }
                crate::sync::wallets::remove_wallet(conn, state.clock.now(), wallet_id, member_id)
                    .await?;
                true
            }
            K::Exchange => {
                let exchange = &connection.discriminator;
                crate::sync::exchanges::delete_connection(&state, conn, exchange, member_id).await?
            }
            K::Amundi => delete_sidecar(&state, &mut *conn, SidecarBank::Amundi, member_id).await?,
            K::Cmes => {
                debug_assert!(lock.covers(K::Cmes));
                state.connectors.cmes_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Cmes, member_id).await?
            }
            K::Cic => {
                debug_assert!(lock.covers(K::Cic));
                state.connectors.cic_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Cic, member_id).await?
            }
            K::Natixis => {
                debug_assert!(lock.covers(K::Natixis));
                state.connectors.natixis_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Natixis, member_id).await?
            }
            K::Linxea => delete_sidecar(&state, &mut *conn, SidecarBank::Linxea, member_id).await?,
            K::TradeRepublic => {
                debug_assert!(lock.covers(K::TradeRepublic));
                delete_sidecar(&state, &mut *conn, SidecarBank::TradeRepublic, member_id).await?
            }
            K::BourseDirect => {
                delete_sidecar(&state, &mut *conn, SidecarBank::BourseDirect, member_id).await?
            }
            K::Bourso => delete_sidecar(&state, &mut *conn, SidecarBank::Bourso, member_id).await?,
            K::Fortuneo => {
                delete_sidecar(&state, &mut *conn, SidecarBank::Fortuneo, member_id).await?
            }
            K::Corum => delete_sidecar(&state, &mut *conn, SidecarBank::Corum, member_id).await?,
            K::Bnp => {
                debug_assert!(lock.covers(K::Bnp));
                connectors::bnp::forget_member(&state, member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Bnp, member_id).await?
            }
            K::Bricks => delete_sidecar(&state, &mut *conn, SidecarBank::Bricks, member_id).await?,
            K::PremiereBrique => {
                // A sign-in still waiting on the sidecar must not bring the connection back.
                crate::ledger::members::find_or_throw(&mut *conn, member_id).await?;
                delete_sidecar(&state, &mut *conn, SidecarBank::PremiereBrique, member_id).await?
            }
            K::Degiro => connectors::degiro::remove_session(&state, &mut *conn, member_id).await?,
            K::Lbp => {
                debug_assert!(lock.covers(K::Lbp));
                connectors::lbp::forget_member(&state, member_id);
                let rows = crate::db::query(crate::db::sql!(
                    "DELETE FROM lbp_session WHERE member_id = ?1"
                ))
                .bind(member_id)
                .execute(&mut *conn)
                .await?;
                rows > 0
            }
            K::Ibkr => {
                let rows = crate::db::query(crate::db::sql!(
                    "DELETE FROM ibkr_connection WHERE member_id = ?1"
                ))
                .bind(member_id)
                .execute(&mut *conn)
                .await?;
                rows > 0
            }
            K::Simplefin => {
                crate::sync::simplefin::delete_connection(&state, conn, member_id).await?
            }
            K::Yomoni => crate::sync::yomoni::delete_connection(&mut *conn, member_id).await?,
            K::Wise => crate::sync::wise::delete_connection(&state, conn, member_id).await?,
            K::Louve => {
                let removal =
                    crate::sync::louve::service::delete_connection_in(&state, conn, member_id)
                        .await?;
                let removed = removal.removed;
                let after_commit = removed.then(|| {
                    let revoke_state = state.clone();
                    Box::new(move || {
                        tokio::spawn(async move {
                            removal.revoke_after_commit(&revoke_state).await;
                        });
                    }) as Box<dyn FnOnce() + Send>
                });
                return Ok(RemovedConnection {
                    removed,
                    after_commit,
                });
            }
            K::EnableBanking => false,
        };
        Ok(RemovedConnection::simple(removed))
    }
}

/// Deletes the session row and voids the sign-ins in flight.
async fn delete_sidecar(
    state: &AppState,
    exec: impl crate::db::DbExec<'_>,
    bank: SidecarBank,
    member_id: i64,
) -> AppResult<bool> {
    let removals = &state.connectors.removals;
    removals.record(bank.as_str(), member_id).await;
    Ok(session::delete_of_member(exec, bank, member_id).await?)
}

// ---------------------------------------------------------------------------
// Track T4 wealth history seam (T2 -> T4)
// ---------------------------------------------------------------------------

struct AccountsHistorySource;

#[async_trait]
impl HistorySource for AccountsHistorySource {
    async fn build_history(
        &self,
        state: &AppState,
        account_ids: &[i64],
        months: i32,
        split: bool,
        member_id: i64,
    ) -> AppResult<Vec<WealthNetWorthPoint>> {
        let mut conn = state.db.pool_handle();
        let points = crate::accounts::history::build_history(
            state,
            &mut conn,
            account_ids,
            months,
            split,
            member_id,
        )
        .await?;
        Ok(points
            .into_iter()
            .map(|p| WealthNetWorthPoint {
                date: p.date,
                total: p.total,
                invested: p.invested,
                pnl: p.pnl,
                accounts: p.accounts.map(|map| {
                    map.into_iter()
                        .map(|(id, ap)| {
                            (
                                id,
                                WealthAccountPoint {
                                    total: ap.total,
                                    invested: ap.invested,
                                    pnl: ap.pnl,
                                },
                            )
                        })
                        .collect()
                }),
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// Track T5 sync seams (T6 sidecars, T3 recurring, T4 SCPI)
// ---------------------------------------------------------------------------

struct ConnectorSidecars;

#[async_trait]
impl SidecarSources for ConnectorSidecars {
    async fn resync_reporting(
        &self,
        state: &AppState,
        source: &'static str,
        member_id: i64,
    ) -> SourceSyncResult {
        use crate::connectors;
        use SidecarBank as Bank;
        match Bank::from_source(source) {
            Some(Bank::Amex) => connectors::amex::resync_reporting(state, member_id).await,
            Some(Bank::Amundi) => connectors::amundi::resync_reporting(state, member_id).await,
            Some(Bank::Bnp) => connectors::bnp::resync_reporting(state, member_id).await,
            Some(Bank::BourseDirect) => {
                connectors::bourse_direct::resync_reporting(state, member_id).await
            }
            Some(Bank::Bourso) => connectors::bourso::resync_reporting(state, member_id).await,
            Some(Bank::Bricks) => connectors::bricks::resync_reporting(state, member_id).await,
            Some(Bank::Lbp) => connectors::lbp::resync_reporting(state, member_id).await,
            Some(Bank::Cic) => connectors::cic::resync_reporting(state, member_id).await,
            Some(Bank::Cmes) => connectors::cmes::resync_reporting(state, member_id).await,
            Some(Bank::Corum) => connectors::corum::resync_reporting(state, member_id).await,
            Some(Bank::Fortuneo) => connectors::fortuneo::resync_reporting(state, member_id).await,
            Some(Bank::Linxea) => connectors::linxea::resync_reporting(state, member_id).await,
            Some(Bank::Natixis) => connectors::natixis::resync_reporting(state, member_id).await,
            Some(Bank::PremiereBrique) => {
                connectors::premiere_brique::resync_reporting(state, member_id).await
            }
            Some(Bank::Sofidy) => connectors::sofidy::resync_reporting(state, member_id).await,
            Some(Bank::TradeRepublic) => {
                connectors::trade_republic::resync_reporting(state, member_id).await
            }
            Some(Bank::BanquePopulaire) => {
                connectors::banque_populaire::BANK
                    .resync_reporting(state, member_id)
                    .await
            }
            Some(Bank::CaisseEpargne) => {
                connectors::caisse_epargne::BANK
                    .resync_reporting(state, member_id)
                    .await
            }
            None if source == "revolut" => {
                connectors::revolut::resync_reporting(state, member_id).await
            }
            None if source == "degiro" => {
                connectors::degiro::resync_reporting(state, member_id).await
            }
            // A missing dispatch must never look like a member who has no account.
            None => SourceSyncResult {
                source: source.to_owned(),
                status: crate::ledger::sidecar::SyncStatus::Failed,
                message: "Unknown sync source".to_owned(),
            },
        }
    }
}

struct BudgetRecurringDetection;

#[async_trait]
impl RecurringDetection for BudgetRecurringDetection {
    async fn detect(&self, state: &AppState, member_id: i64, today: NaiveDate) -> AppResult<()> {
        crate::budget::detection::detect(state, member_id, today)
            .await
            .map(|_| ())
    }
}

struct WealthLouveScpi;

#[async_trait]
impl LouveScpi for WealthLouveScpi {
    async fn reconcile(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        funds: &[LouveSyncedFund],
        unsupported: &[LouveUnsupportedFund],
        synced_at: DateTime<Utc>,
    ) -> AppResult<Vec<(String, LouveScpiOutcome)>> {
        let mapped_funds: Vec<WealthSyncedFund> = funds
            .iter()
            .map(|f| WealthSyncedFund {
                fund_code: f.fund_code.clone(),
                label: f.label.clone(),
                quantity: f.quantity,
                subscription_price: f.subscription_price,
                withdrawal_price: f.withdrawal_price,
                management_company: f.management_company.clone(),
                isin: f.isin.clone(),
                annual_distribution_per_share: f.annual_distribution_per_share,
                distribution_frequency: f.distribution_frequency.map(|d| {
                    match d {
                        LouveDistFreq::Monthly => "MONTHLY",
                        LouveDistFreq::Quarterly => "QUARTERLY",
                    }
                    .to_owned()
                }),
            })
            .collect();
        let mapped_unsupported: Vec<WealthUnsupportedFund> = unsupported
            .iter()
            .map(|u| WealthUnsupportedFund {
                fund_code: u.fund_code.clone(),
                label: u.label.clone(),
            })
            .collect();
        let outcomes = crate::wealth::scpi::reconciler::reconcile(
            conn,
            member_id,
            WealthScpiProvider::Louve,
            &mapped_funds,
            &mapped_unsupported,
            synced_at,
        )
        .await?;
        Ok(outcomes
            .into_iter()
            .map(|(code, o)| (code, map_louve_outcome(o)))
            .collect())
    }
}

fn map_louve_outcome(o: WealthScpiOutcome) -> LouveScpiOutcome {
    match o {
        WealthScpiOutcome::Created => LouveScpiOutcome::Created,
        WealthScpiOutcome::Linked => LouveScpiOutcome::Linked,
        WealthScpiOutcome::Updated => LouveScpiOutcome::Updated,
        WealthScpiOutcome::PriceIncomplete => LouveScpiOutcome::PriceIncomplete,
        WealthScpiOutcome::Ambiguous => LouveScpiOutcome::Ambiguous,
        WealthScpiOutcome::Ignored => LouveScpiOutcome::Ignored,
        WealthScpiOutcome::MissingAtProvider => LouveScpiOutcome::MissingAtProvider,
        WealthScpiOutcome::UnsupportedOwnership => LouveScpiOutcome::UnsupportedOwnership,
    }
}

// ---------------------------------------------------------------------------
// Track T6 connector seams (SCPI, savings)
// ---------------------------------------------------------------------------

struct WealthConnectorScpi;

#[async_trait]
impl ConnectorScpiFunds for WealthConnectorScpi {
    async fn reconcile(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ConnectorScpiProvider,
        funds: &[ConnectorSyncedFund],
        synced_at: DateTime<Utc>,
    ) -> AppResult<Vec<(String, ConnectorScpiOutcome)>> {
        let wealth_provider = match provider {
            ConnectorScpiProvider::Corum => WealthScpiProvider::Corum,
            ConnectorScpiProvider::Sofidy => WealthScpiProvider::Sofidy,
        };
        let mapped: Vec<WealthSyncedFund> = funds
            .iter()
            .map(|f| WealthSyncedFund {
                fund_code: f.fund_code.clone(),
                label: f.label.clone(),
                quantity: f.quantity,
                subscription_price: f.subscription_price,
                withdrawal_price: f.withdrawal_price,
                management_company: None,
                isin: None,
                annual_distribution_per_share: None,
                distribution_frequency: None,
            })
            .collect();
        let outcomes = crate::wealth::scpi::reconciler::reconcile(
            conn,
            member_id,
            wealth_provider,
            &mapped,
            &[],
            synced_at,
        )
        .await?;
        Ok(outcomes
            .into_iter()
            .map(|(code, o)| (code, map_connector_scpi_outcome(o)))
            .collect())
    }

    async fn close_unlisted(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ConnectorScpiProvider,
        listed: &HashSet<String>,
        now: DateTime<Utc>,
    ) -> AppResult<usize> {
        RecordedScpiFunds
            .close_unlisted(conn, member_id, provider, listed, now)
            .await
    }
}

fn map_connector_scpi_outcome(o: WealthScpiOutcome) -> ConnectorScpiOutcome {
    match o {
        WealthScpiOutcome::Created => ConnectorScpiOutcome::Created,
        WealthScpiOutcome::Linked => ConnectorScpiOutcome::Linked,
        WealthScpiOutcome::Updated => ConnectorScpiOutcome::Updated,
        WealthScpiOutcome::PriceIncomplete => ConnectorScpiOutcome::PriceIncomplete,
        WealthScpiOutcome::Ambiguous => ConnectorScpiOutcome::Ambiguous,
        WealthScpiOutcome::Ignored => ConnectorScpiOutcome::Ignored,
        WealthScpiOutcome::MissingAtProvider | WealthScpiOutcome::UnsupportedOwnership => {
            ConnectorScpiOutcome::MissingAtProvider
        }
    }
}

struct WealthSavingsAutoConfig;

#[async_trait]
impl SavingsAutoConfig for WealthSavingsAutoConfig {
    async fn configure_if_missing(
        &self,
        conn: &mut DbHandle<'_>,
        account_id: i64,
        account_type: AccountType,
    ) -> crate::db::Result<bool> {
        let (product, rate, ceiling) = match account_type {
            AccountType::LivretA => (
                SavingsProduct::LivretA,
                RegulatedRates::LIVRET_A,
                RegulatedRates::LIVRET_A_CEILING,
            ),
            AccountType::Ldds => (
                SavingsProduct::Ldds,
                RegulatedRates::LDDS,
                RegulatedRates::LDDS_CEILING,
            ),
            AccountType::Lep => (
                SavingsProduct::Lep,
                RegulatedRates::LEP,
                RegulatedRates::LEP_CEILING,
            ),
            _ => return Ok(false),
        };
        insert_if_absent(
            conn,
            &SavingsConfig {
                account_id,
                product,
                annual_rate: rate.parse().expect("regulated rate literal"),
                rate_basis: RateBasis::Net,
                tax_rate_pct: None,
                ceiling: Some(ceiling.parse().expect("regulated ceiling literal")),
            },
        )
        .await
    }
}
