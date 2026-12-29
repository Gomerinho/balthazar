//! The composition root: plugs into `AppState` the few adapters a module needs because it cannot call the
//! other side directly, or because there is more than one implementation. No SQL, no business rule.

use std::sync::{Arc, OnceLock, Weak};

use crate::db::DbHandle;
use async_trait::async_trait;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::accounts::analysis::etf_sources;
use crate::accounts::seams::{
    BankLogos as AccountBankLogos, ConnectionKind, ConnectionRef, ConnectionRemoval,
    DashboardGoals, PropertyValuer, RemovalLock, RemovedConnection,
};
use crate::connectors::registry;
use crate::connectors::seams::BankLogos as ConnectorBankLogos;
use crate::error::{AppError, AppResult};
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

/// Plugs every adapter into `inner`.
pub(crate) fn wire_all(inner: &mut Inner) -> StateRef {
    let state_ref = StateRef::default();
    let bank_logos = Arc::new(EnableBankingLogos(state_ref.clone()));

    inner.accounts.goals = Arc::new(WealthDashboardGoals);
    inner.accounts.bank_logos = bank_logos.clone();
    inner.accounts.connections = Arc::new(SyncConnectionRemoval(state_ref.clone()));
    inner.accounts.property_valuation = Arc::new(WealthPropertyValuer);
    inner.accounts.analysis.etf_compositions = etf_sources::providers(&inner.market);
    inner.connectors.seams.bank_logos = bank_logos;

    state_ref
}

// ---------------------------------------------------------------------------
// Enable Banking bank logos
// ---------------------------------------------------------------------------

/// Traits because neither side can call `sync`: `accounts` is a layer below it, and `sync` already names
/// `connectors`.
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
// What accounts calls in wealth, sync and connectors
// ---------------------------------------------------------------------------

/// A trait because `wealth` reads `accounts`: a direct call back would be a cycle.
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

/// A trait because `wealth` reads `accounts`: a direct call back would be a cycle.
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

/// Removes the connection feeding a deleted account inside the account deletion's own transaction, so both
/// roll back together. A trait because `accounts` is a layer below `sync` and `connectors`.
struct SyncConnectionRemoval(StateRef);

#[async_trait]
impl ConnectionRemoval for SyncConnectionRemoval {
    fn requires_lock(&self, kind: ConnectionKind) -> bool {
        lock_of(kind).is_some()
    }

    async fn lock_for_removal(&self, kind: ConnectionKind) -> RemovalLock {
        match (self.0.get(), lock_of(kind)) {
            (Some(state), Some(lock)) => RemovalLock::new(kind, lock(&state).await),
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
                crate::sync::wallets::remove_wallet_if_owned(
                    conn,
                    state.clock.now(),
                    wallet_id,
                    member_id,
                )
                .await?
            }
            K::Exchange => {
                let exchange = &connection.discriminator;
                crate::sync::exchanges::delete_connection(&state, conn, exchange, member_id).await?
            }
            K::Bank(bank) => match registry::connector(bank).removal {
                Some(removal) => {
                    debug_assert!(removal.lock.is_none() || lock.covers(connection.kind));
                    (removal.remove)(bank, &state, conn, member_id).await?
                }
                None => false,
            },
            K::Ibkr => {
                crate::sync::ibkr::connection::delete_by_member(&mut *conn, member_id).await?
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

fn lock_of(kind: ConnectionKind) -> Option<registry::LockFn> {
    match kind {
        ConnectionKind::Bank(bank) => registry::connector(bank).removal?.lock,
        _ => None,
    }
}
