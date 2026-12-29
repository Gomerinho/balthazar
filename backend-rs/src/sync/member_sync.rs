//! MemberSyncService: the per-member "sync everything" entry points that the scheduler, the
//! startup sync and the MCP sync tool run (track T8 schedules them). One source never stops the
//! others: each source always yields a result.

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::FutureExt;

use super::{enable_banking, exchanges, finary, ibkr, louve, simplefin, wallets, wise, yomoni};
use crate::AppState;
use crate::ledger::reconstruct;
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult, SyncStatus, same};
use crate::ledger::transfers;

/// The order every run follows. Revolut owns the IBAN row before Enable Banking: the Enable
/// Banking fallback matches by IBAN and only refreshes balance and uid. It mixes the bank
/// connectors with the other sources, so it is written out; every connector is in it once, or
/// this does not compile.
pub const CANONICAL_ORDER: &[&str] = &[
    SidecarBank::Revolut.source(),
    "enable-banking",
    "enable-banking-retry",
    SidecarBank::TradeRepublic.source(),
    SidecarBank::Bourso.source(),
    SidecarBank::BourseDirect.source(),
    SidecarBank::Amundi.source(),
    SidecarBank::Fortuneo.source(),
    SidecarBank::Amex.source(),
    "ibkr",
    simplefin::SOURCE,
    wise::SOURCE,
    yomoni::SOURCE,
    "crypto-exchanges",
    "wallets",
    "finary",
    SidecarBank::Degiro.source(),
    SidecarBank::Cmes.source(),
    SidecarBank::Cic.source(),
    SidecarBank::Corum.source(),
    SidecarBank::Natixis.source(),
    SidecarBank::Linxea.source(),
    SidecarBank::CaisseEpargne.source(),
    SidecarBank::BanquePopulaire.source(),
    SidecarBank::Lbp.source(),
    SidecarBank::Bnp.source(),
    SidecarBank::Bricks.source(),
    SidecarBank::PremiereBrique.source(),
    SidecarBank::Sofidy.source(),
    "louve",
];

const _: () = {
    let mut bank = 0;
    while bank < SidecarBank::ALL.len() {
        let (mut at, mut found) = (0, 0);
        while at < CANONICAL_ORDER.len() {
            if same(CANONICAL_ORDER[at], SidecarBank::ALL[bank].source()) {
                found += 1;
            }
            at += 1;
        }
        assert!(
            found == 1,
            "CANONICAL_ORDER names every bank connector once"
        );
        bank += 1;
    }
};

/// Each connector decides whether the saved session can run without user input.
#[async_trait]
pub trait SidecarSources: Send + Sync {
    async fn resync_reporting(
        &self,
        state: &AppState,
        source: &'static str,
        member_id: i64,
    ) -> SourceSyncResult;
}

/// What every sidecar service reports for a member without a session.
pub struct NoSidecarSessions;

#[async_trait]
impl SidecarSources for NoSidecarSessions {
    async fn resync_reporting(
        &self,
        _state: &AppState,
        source: &'static str,
        _member_id: i64,
    ) -> SourceSyncResult {
        result(source, SyncStatus::SkippedNotConnected, "No active session")
    }
}

/// Scheduled and full member syncs share the same sources and post-import work.
pub async fn resync_scheduled(state: &AppState, member_id: i64) -> Vec<SourceSyncResult> {
    resync_for_user(state, member_id, None).await
}

/// resyncForUser: every source, or only those in `sources`, in the canonical order.
pub async fn resync_for_user(
    state: &AppState,
    member_id: i64,
    sources: Option<&HashSet<String>>,
) -> Vec<SourceSyncResult> {
    let started = state.clock.now();
    let mut results = Vec::new();
    for &source in CANONICAL_ORDER {
        if sources.is_none_or(|s| s.contains(source)) {
            results.push(execute_source(state, source, member_id).await);
        }
    }
    after_import(state, member_id, started, &results).await;
    results
}

async fn after_import(
    state: &AppState,
    member_id: i64,
    started: DateTime<Utc>,
    results: &[SourceSyncResult],
) {
    transfers::after_import(
        &state.db,
        &*state.ledger.dividends,
        member_id,
        started,
        state.clock.today(),
        state.clock.now(),
    )
    .await;
    // Back-propagate the ledger into the balance curves of the member's non-sidecar accounts
    // once per cycle, and only when a source actually imported something (sidecar banks are
    // swept by their own queued job): a failure is logged and never fails the sync.
    if !results.iter().any(|r| r.status == SyncStatus::Synced) {
        return;
    }
    if let Err(e) = reconstruct::reconstruct_member_accounts(
        state.ledger.reconstructor(&state.db, &state.clock),
        member_id,
    )
    .await
    {
        tracing::warn!("History reconstruction failed (member={member_id}): {e}");
    }
}

async fn execute_source(
    state: &AppState,
    source: &'static str,
    member_id: i64,
) -> SourceSyncResult {
    let run = AssertUnwindSafe(run_source(state, source, member_id)).catch_unwind();
    match run.await {
        Ok(result) => result,
        Err(_) => {
            tracing::error!("{source} sync failed unexpectedly for member {member_id}");
            result(source, SyncStatus::Failed, "Unexpected sync error")
        }
    }
}

async fn run_source(state: &AppState, source: &'static str, member_id: i64) -> SourceSyncResult {
    match source {
        "enable-banking" => enable_banking::resync_all_reporting(state, member_id).await,
        "enable-banking-retry" => enable_banking::retry_failed_reporting(state, member_id).await,
        "ibkr" => ibkr::resync_reporting(state, member_id).await,
        simplefin::SOURCE => simplefin::resync_reporting(state, member_id).await,
        wise::SOURCE => wise::resync_reporting(state, member_id).await,
        yomoni::SOURCE => yomoni::resync_reporting(state, member_id).await,
        "crypto-exchanges" => exchanges::resync_all_reporting(state, member_id).await,
        "wallets" => match wallets::resync_all(state, member_id).await {
            Ok(summary) => wallets_result(&summary),
            Err(e) => {
                tracing::error!("Could not list the wallets of member {member_id}: {e}");
                result("wallets", SyncStatus::Failed, "Unexpected sync error")
            }
        },
        "finary" => match finary::auto_sync(state, member_id).await {
            Ok(response) => finary_result(response.status),
            Err(e) => {
                tracing::error!("Finary sync failed unexpectedly for member {member_id}: {e}");
                result("finary", SyncStatus::Failed, "Unexpected sync error")
            }
        },
        "louve" => louve::resync_reporting(state, member_id).await,
        _ => {
            state
                .sync
                .sidecars()
                .resync_reporting(state, source, member_id)
                .await
        }
    }
}

fn wallets_result(summary: &wallets::ResyncSummary) -> SourceSyncResult {
    if summary.total == 0 {
        result("wallets", SyncStatus::SkippedNotConnected, "No wallets")
    } else if !summary.failed.is_empty() {
        result("wallets", SyncStatus::Failed, "Some wallet chains failed")
    } else {
        result("wallets", SyncStatus::Synced, "")
    }
}

fn finary_result(status: finary::AutoSyncStatus) -> SourceSyncResult {
    use finary::AutoSyncStatus::*;
    match status {
        Ok => result("finary", SyncStatus::Synced, ""),
        TotpRequired => result("finary", SyncStatus::NeedsReauth, "TOTP required"),
        NeedsMapping => result(
            "finary",
            SyncStatus::Synced,
            "Manual mapping still required",
        ),
        NotConnected => result(
            "finary",
            SyncStatus::SkippedNotConnected,
            "No connected Finary session",
        ),
    }
}

fn result(source: &str, status: SyncStatus, message: &str) -> SourceSyncResult {
    SourceSyncResult {
        source: source.to_owned(),
        status,
        message: message.to_owned(),
    }
}
