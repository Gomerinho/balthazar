//! What each bank connector does; who it is lives in `ledger` ([`SidecarBank`]). Every list of
//! connectors (routes, syncs, removals, recovery, cleanups, MCP, admin) reads this table.

use std::any::Any;
use std::future::Future;

use futures::future::BoxFuture;

use super::sidecar::session;
use super::{
    amex, amundi, banque_populaire, bnp, bourse_direct, bourso, bpce, bricks, caisse_epargne, cic,
    cmes, corum, degiro, fortuneo, lbp, linxea, natixis, premiere_brique, revolut, sofidy,
    trade_republic,
};
use crate::AppState;
use crate::db::{self, DbHandle};
use crate::error::AppResult;
use crate::http::routes::Routes;
use crate::ledger::members;
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult};

/// The shared Docker base images a sidecar's `/health` answers with.
const PYTHON: &str = "sidecar-python";
const CHROMIUM: &str = "sidecar-chromium";
const CAMOUFOX: &str = "sidecar-camoufox";

pub type SyncFn = fn(&AppState, i64) -> BoxFuture<'_, SourceSyncResult>;
pub type RecoverFn = fn(&AppState) -> BoxFuture<'_, db::Result<u64>>;
pub type LockFn = fn(&AppState) -> BoxFuture<'_, Guard>;
/// Whatever must stay alive while a connection is removed.
pub type Guard = Box<dyn Any + Send + Sync>;
/// Removes the member's connection in the caller's transaction; whether there was one.
pub type RemoveFn = for<'a, 'c> fn(
    SidecarBank,
    &'a AppState,
    &'a mut DbHandle<'c>,
    i64,
) -> BoxFuture<'a, AppResult<bool>>;

pub struct Connector {
    pub routes: fn(&mut Routes),
    pub sync: Resync,
    /// Turns the syncs a restart interrupted into retryable failures. None: nothing is queued.
    pub recover: Option<RecoverFn>,
    /// Present exactly when the spec names a connection, which the start checks.
    pub removal: Option<Removal>,
    /// Drops the sign-ins nobody finished, every minute. None: they expire when next read.
    pub evict_pending_logins: Option<fn(&AppState)>,
    /// Deletes, daily, the remote browser profiles of removed connections.
    pub reconcile_profiles: Option<fn(&AppState) -> BoxFuture<'_, ()>>,
    pub sessions: Sessions,
    /// Part of MCP's broker sync: a new connector joins it only on purpose.
    pub broker: bool,
    /// The sidecar image the admin instance check expects. None: it is not probed.
    pub image: Option<&'static str>,
}

/// What "sync everything" does for a connector.
pub enum Resync {
    /// The saved session is read without the member.
    Scheduled(SyncFn),
    /// A sign-in is always interactive: the scheduled run only says so.
    Manual(SyncFn),
}

impl Resync {
    pub fn run(&self) -> SyncFn {
        match *self {
            Self::Scheduled(run) | Self::Manual(run) => run,
        }
    }
}

pub struct Removal {
    /// The connector's write lock, taken before the transaction opens. None: it has none.
    pub lock: Option<LockFn>,
    pub remove: RemoveFn,
}

/// Where the member's session with the connector is stored.
pub enum Sessions {
    /// A `sidecar_session` row under the connector's code, which holds what [`Columns`] allows.
    Shared(Columns),
    Table(&'static str),
}

/// The columns of `sidecar_session` that only some connectors fill: empty for the others. Every
/// write of the table is held to this (`sidecar::session`).
#[derive(Clone, Copy)]
pub struct Columns {
    /// `encrypted_credentials`, kept to sign in again.
    pub credentials: bool,
    pub unsupported_contracts: bool,
    pub skipped_accounts: bool,
    /// `last_sync_life_ambiguous` other than zero.
    pub life_ambiguous: bool,
    /// Whether it names a `region`: then every row has one. None: the column stays empty.
    pub region: Option<fn(&str) -> bool>,
}

impl Columns {
    const NONE: Self = Self {
        credentials: false,
        unsupported_contracts: false,
        skipped_accounts: false,
        life_ambiguous: false,
        region: None,
    };
    const CREDENTIALS: Self = Self {
        credentials: true,
        ..Self::NONE
    };
}

/// A variant missing here does not compile, nor does one listed twice.
#[deny(unreachable_patterns)]
pub fn connector(bank: SidecarBank) -> Connector {
    use SidecarBank as Bank;
    match bank {
        Bank::Amex => Connector {
            routes: amex::register,
            sync: Resync::Scheduled(|s, m| Box::pin(amex::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(amex::recover_interrupted_syncs(s))),
            removal: None,
            evict_pending_logins: Some(|s| {
                amex::evict_expired_pending_logins(s);
            }),
            reconcile_profiles: Some(|s| {
                Box::pin(async move {
                    amex::reconcile_remote_profiles(s).await;
                })
            }),
            sessions: Sessions::Shared(Columns::CREDENTIALS),
            broker: true,
            image: Some(PYTHON),
        },
        Bank::Amundi => Connector {
            routes: amundi::register,
            sync: Resync::Scheduled(|s, m| Box::pin(amundi::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(amundi::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::BanquePopulaire => Connector {
            routes: banque_populaire::register,
            sync: Resync::Scheduled(|s, m| Box::pin(banque_populaire::BANK.resync_reporting(s, m))),
            recover: Some(|s| Box::pin(banque_populaire::recover_interrupted_syncs(s))),
            removal: None,
            evict_pending_logins: Some(|s| {
                bpce::evict_expired_pending_logins(s);
            }),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns {
                unsupported_contracts: true,
                region: Some(banque_populaire::is_region),
                ..Columns::CREDENTIALS
            }),
            broker: false,
            image: Some(CHROMIUM),
        },
        Bank::Bnp => Connector {
            routes: bnp::register,
            sync: Resync::Scheduled(|s, m| Box::pin(bnp::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(bnp::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| Box::pin(held(bnp::write_lock_owned(s)))),
                remove: |bank, s, c, m| {
                    bnp::forget_member(s, m);
                    Box::pin(shared_session(bank, s, c, m))
                },
            }),
            evict_pending_logins: Some(bnp::evict_expired_pending_logins),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CAMOUFOX),
        },
        Bank::BourseDirect => Connector {
            routes: bourse_direct::register,
            sync: Resync::Scheduled(|s, m| Box::pin(bourse_direct::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(bourse_direct::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::Bourso => Connector {
            routes: bourso::register,
            sync: Resync::Scheduled(|s, m| Box::pin(bourso::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(bourso::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: Some(|s| {
                bourso::evict_expired_pending_logins(s);
            }),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns {
                skipped_accounts: true,
                ..Columns::CREDENTIALS
            }),
            broker: true,
            image: Some(PYTHON),
        },
        Bank::Bricks => Connector {
            routes: bricks::register,
            sync: Resync::Scheduled(|s, m| Box::pin(bricks::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(bricks::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CAMOUFOX),
        },
        Bank::CaisseEpargne => Connector {
            routes: caisse_epargne::register,
            sync: Resync::Scheduled(|s, m| Box::pin(caisse_epargne::BANK.resync_reporting(s, m))),
            recover: Some(|s| Box::pin(caisse_epargne::recover_interrupted_syncs(s))),
            removal: None,
            evict_pending_logins: Some(|s| {
                bpce::evict_expired_pending_logins(s);
            }),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns {
                unsupported_contracts: true,
                ..Columns::CREDENTIALS
            }),
            broker: false,
            image: Some(CHROMIUM),
        },
        Bank::Cic => Connector {
            routes: cic::register,
            sync: Resync::Scheduled(|s, m| Box::pin(cic::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(cic::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| Box::pin(held(s.connectors.cic_logins.write_lock_owned()))),
                remove: |bank, s, c, m| {
                    s.connectors.cic_logins.forget_member(m);
                    Box::pin(shared_session(bank, s, c, m))
                },
            }),
            evict_pending_logins: Some(cic::evict_expired_pending_credentials),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::CREDENTIALS),
            broker: false,
            image: Some(PYTHON),
        },
        Bank::Cmes => Connector {
            routes: cmes::register,
            sync: Resync::Scheduled(|s, m| Box::pin(cmes::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(cmes::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| Box::pin(held(s.connectors.cmes_logins.write_lock_owned()))),
                remove: |bank, s, c, m| {
                    s.connectors.cmes_logins.forget_member(m);
                    Box::pin(shared_session(bank, s, c, m))
                },
            }),
            evict_pending_logins: Some(|s| {
                s.connectors.cmes_logins.evict_expired(s.clock.now());
            }),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::CREDENTIALS),
            broker: true,
            image: Some(PYTHON),
        },
        Bank::Corum => Connector {
            routes: corum::register,
            sync: Resync::Scheduled(|s, m| Box::pin(corum::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(corum::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns {
                life_ambiguous: true,
                ..Columns::CREDENTIALS
            }),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::Fortuneo => Connector {
            routes: fortuneo::register,
            sync: Resync::Scheduled(|s, m| Box::pin(fortuneo::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(fortuneo::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::TradeRepublic => Connector {
            routes: trade_republic::register,
            sync: Resync::Scheduled(|s, m| Box::pin(trade_republic::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(trade_republic::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| {
                    Box::pin(held(s.connectors.trade_republic.session_write_lock_owned()))
                }),
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::Lbp => Connector {
            routes: lbp::register,
            sync: Resync::Scheduled(|s, m| Box::pin(lbp::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(lbp::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| Box::pin(held(lbp::write_lock_owned(s)))),
                remove: |_, s, c, m| Box::pin(lbp::remove_session(s, c, m)),
            }),
            evict_pending_logins: Some(lbp::evict_expired_pending_logins),
            reconcile_profiles: None,
            sessions: Sessions::Table("lbp_session"),
            broker: true,
            image: Some(CHROMIUM),
        },
        Bank::Linxea => Connector {
            routes: linxea::register,
            sync: Resync::Scheduled(|s, m| Box::pin(linxea::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(linxea::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| Box::pin(shared_session(bank, s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            // No code of ours writes credentials for Linxea; its rows were always
            // allowed to hold some, so saving such a row must not be refused.
            sessions: Sessions::Shared(Columns::CREDENTIALS),
            broker: false,
            image: None,
        },
        Bank::Natixis => Connector {
            routes: natixis::register,
            sync: Resync::Scheduled(|s, m| Box::pin(natixis::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(natixis::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: Some(|s| Box::pin(held(s.connectors.natixis_logins.write_lock_owned()))),
                remove: |bank, s, c, m| {
                    s.connectors.natixis_logins.forget_member(m);
                    Box::pin(shared_session(bank, s, c, m))
                },
            }),
            evict_pending_logins: Some(|s| {
                s.connectors.natixis_logins.evict_expired(s.clock.now());
            }),
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: Some(PYTHON),
        },
        Bank::Sofidy => Connector {
            routes: sofidy::register,
            sync: Resync::Scheduled(|s, m| Box::pin(sofidy::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(sofidy::recover_interrupted_syncs(s))),
            removal: None,
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: true,
            image: None,
        },
        Bank::PremiereBrique => Connector {
            routes: premiere_brique::register,
            sync: Resync::Scheduled(|s, m| Box::pin(premiere_brique::resync_reporting(s, m))),
            recover: Some(|s| Box::pin(premiere_brique::recover_interrupted_syncs(s))),
            removal: Some(Removal {
                lock: None,
                remove: |bank, s, c, m| {
                    Box::pin(async move {
                        // A sign-in still waiting on the sidecar must not bring the connection
                        // back.
                        members::find_or_throw(&mut *c, m).await?;
                        shared_session(bank, s, c, m).await
                    })
                },
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Shared(Columns::NONE),
            broker: false,
            image: Some(CAMOUFOX),
        },
        // Its own sidecar contract: no job to recover, and deleting accounts keeps the session.
        Bank::Revolut => Connector {
            routes: revolut::register,
            sync: Resync::Manual(|s, m| Box::pin(revolut::resync_reporting(s, m))),
            recover: None,
            removal: None,
            evict_pending_logins: Some(|s| {
                revolut::evict_expired_pending_logins(s);
            }),
            reconcile_profiles: Some(|s| {
                Box::pin(async move {
                    revolut::reconcile_remote_profiles(s).await;
                })
            }),
            sessions: Sessions::Table("revolut_session"),
            broker: false,
            image: Some(PYTHON),
        },
        // Its own sidecar contract: it syncs in the request, so there is no job to recover.
        Bank::Degiro => Connector {
            routes: degiro::register,
            sync: Resync::Scheduled(|s, m| Box::pin(degiro::resync_reporting(s, m))),
            recover: None,
            removal: Some(Removal {
                lock: None,
                remove: |_, s, c, m| Box::pin(degiro::remove_session(s, c, m)),
            }),
            evict_pending_logins: None,
            reconcile_profiles: None,
            sessions: Sessions::Table("degiro_session"),
            broker: true,
            image: Some(PYTHON),
        },
    }
}

async fn held<G: Send + Sync + 'static>(lock: impl Future<Output = G>) -> Guard {
    Box::new(lock.await)
}

/// Deletes the `sidecar_session` row and voids the sign-ins in flight.
async fn shared_session(
    bank: SidecarBank,
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
) -> AppResult<bool> {
    let removals = &state.connectors.removals;
    removals.record(bank.as_str(), member_id).await;
    Ok(session::delete_of_member(conn, bank, member_id).await?)
}
