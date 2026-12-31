//! The application: its state, its start and its stop.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use axum::Router;
use tokio::net::TcpListener;

use crate::auth::access_key::UsageThrottle;
use crate::auth::jwt::Jwt;
use crate::auth::password::TimingEqualizer;
use crate::clock::{AppClock, Clock, FixedClock, SystemClock};
use crate::config::Config;
use crate::crypto::CryptoEncryption;
use crate::http::rate_limit::RateLimiter;

/// Set by the binary first thing, so readiness is logged from process start.
pub static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Everything a handler needs, shared by every request.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub config: Config,
    pub db: crate::db::Db,
    pub clock: AppClock,
    pub jwt: Jwt,
    pub crypto: CryptoEncryption,
    pub limits: RateLimiter,
    /// Provider HTTP. Calls to sidecars use the connector pool with redirects disabled.
    pub http: reqwest::Client,
    pub setup_complete: AtomicBool,
    /// The CORS origins and secure-cookie mode the middleware reads on every request.
    pub security_settings: crate::auth::settings::SecurityCache,
    /// Asks `run` to stop serving so the caller starts again (an archive import is staged).
    pub restart: RestartSignal,
    /// What became of the archive import staged before this start, if one was.
    pub archive_import: Mutex<Option<crate::db::archive::ImportOutcome>>,
    /// Held while an archive upload is read and staged: one at a time bounds the memory it takes.
    pub archive_upload: tokio::sync::Mutex<()>,
    pub login_timing: TimingEqualizer,
    pub access_key_usage: UsageThrottle,
    /// The ledger's plug-in points (prices, merchant knowledge base).
    pub ledger: crate::ledger::Ledger,
    /// The admin module's in-memory state (Enable Banking call log, release check cache).
    pub admin: crate::admin::Runtime,
    /// The budget module's plug-in points (AI categorizer, logo source) and job state.
    pub budget: crate::budget::BudgetState,
    /// What accounts calls in the modules above it or that read it (goals, bank logos, sync
    /// connections, property valuation), and its own caches.
    pub accounts: crate::accounts::Seams,
    /// The import preview stores.
    pub transfer: crate::transfer::Transfer,
    /// The sync module's own state.
    pub sync: crate::sync::SyncHooks,
    /// The sidecar connectors' base URLs, shared key, sync executors and plug-in points.
    pub connectors: crate::connectors::Connectors,
    /// Price, FX and instrument data providers with their caches.
    pub market: crate::market::Market,
    /// Process-local scheduler state.
    pub jobs: crate::jobs::JobsState,
    /// The MCP server's active sessions.
    pub mcp: crate::mcp::Runtime,
    /// Dev-only in-process HTTP replay server, kept alive for the lifetime of this state.
    replay: Mutex<Option<crate::http::replay::ReplayServer>>,
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    pub(crate) fn downgrade(&self) -> Weak<Inner> {
        Arc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(weak: &Weak<Inner>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    pub fn new(config: Config, db: crate::db::Db, clock: Arc<dyn Clock>) -> anyhow::Result<Self> {
        let clock = AppClock::new(clock, config.timezone);
        let connectors = crate::connectors::Connectors::new(&config)?;
        let crypto = CryptoEncryption::new(&config.crypto_key)?;
        let http = crate::http::http_client_builder(None)
            .user_agent(crate::http::APP_USER_AGENT)
            .connect_timeout(crate::http::CONNECT_TIMEOUT)
            // The price and logo sites do redirect. An exchange's API key takes a client of its own.
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()?;
        let market = crate::market::Market::new(&config, &db, &http, &clock);
        let jobs = crate::jobs::JobsState::new(db.clone(), clock.clone());
        let mut ledger = crate::ledger::Ledger::new(db.clone());
        ledger.prices = market.price_read();
        ledger.screen_prices = market.screen_price_read();
        ledger.dividends = crate::wealth::dividends::classifier();
        let budget = crate::budget::BudgetState::default();
        budget.ai.set(Arc::new(crate::ai::DynamicCategorizer::new(
            db.clone(),
            crypto.clone(),
        )));
        let mut inner = Inner {
            jwt: Jwt::new(&config.jwt, clock.clone())?,
            limits: RateLimiter::new(clock.clone()),
            transfer: crate::transfer::Transfer::new(&clock),
            crypto,
            http,
            clock,
            config,
            ledger,
            market,
            jobs,
            budget,
            accounts: crate::accounts::Seams::default(),
            sync: crate::sync::SyncHooks::new(db.clone()),
            connectors,
            db,
            setup_complete: AtomicBool::new(false),
            security_settings: crate::auth::settings::SecurityCache::default(),
            restart: RestartSignal::default(),
            archive_import: Mutex::new(None),
            archive_upload: tokio::sync::Mutex::new(()),
            login_timing: TimingEqualizer::default(),
            access_key_usage: UsageThrottle::default(),
            admin: crate::admin::Runtime::default(),
            mcp: crate::mcp::Runtime::default(),
            replay: Mutex::new(None),
        };
        let state_ref = crate::wiring::wire_all(&mut inner);
        let state = Self(Arc::new(inner));
        state_ref.set(&state);
        Ok(state)
    }
}

/// A request to stop serving and start again, from a handler to `run`. It is never cleared: a
/// state serves one run.
#[derive(Debug, Default)]
pub struct RestartSignal {
    requested: AtomicBool,
    wake: tokio::sync::Notify,
}

impl RestartSignal {
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    async fn requested(&self) {
        if !self.is_requested() {
            self.wake.notified().await;
        }
    }
}

/// Why `run` returned: the caller asked to stop, or a handler asked for a new start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Stopped,
    Restart,
}

impl AppState {
    /// What became of the archive import staged before this start, if one was.
    pub fn archive_import_outcome(&self) -> Option<crate::db::archive::ImportOutcome> {
        self.archive_import
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn take_archive_import_outcome(&self) -> Option<crate::db::archive::ImportOutcome> {
        self.archive_import
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn set_archive_import_outcome(&self, outcome: Option<crate::db::archive::ImportOutcome>) {
        *self
            .archive_import
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = outcome;
    }

    fn set_replay_server(&self, server: Option<crate::http::replay::ReplayServer>) {
        *self
            .replay
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = server;
    }
}

/// The application router with every module's routes and the security layers.
pub fn app(state: AppState) -> Router {
    crate::routes::build(crate::routes::all(), state)
}

/// Connects, migrates, seeds the environment admin and serves until SIGINT or SIGTERM, or until
/// an archive import asks for a restart ([`Exit::Restart`]: the caller loads its configuration
/// again and calls `serve` again, which applies the staged import).
pub async fn serve(config: Config, listener: TcpListener) -> anyhow::Result<Exit> {
    let clock: Arc<dyn Clock> = match config.dev_now {
        Some(now) => {
            tracing::warn!("Using fixed dev clock (PICSOU_DEV_NOW={now})");
            Arc::new(FixedClock::new(now))
        }
        None => Arc::new(SystemClock),
    };
    serve_with_shutdown(config, listener, clock, shutdown_signal()).await
}

pub async fn serve_with_shutdown(
    config: Config,
    listener: TcpListener,
    clock: Arc<dyn Clock>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<Exit> {
    let state = start(config, clock).await?;
    run(state, listener, shutdown).await
}

/// Serves a started state until `shutdown` resolves or a handler requests a restart, then closes
/// the database.
pub async fn run(
    state: AppState,
    listener: TcpListener,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<Exit> {
    let started = PROCESS_START.get().copied().unwrap_or_else(Instant::now);
    let addr = listener.local_addr()?;
    let db = state.db.clone();
    let restart_state = state.clone();
    let restart_watch = state.clone();
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let schedulers = crate::jobs::spawn_schedulers(state.clone(), stop_rx);
    let app = app(state);
    tracing::info!(
        "Started Picsou on {addr}: ready {} ms after process start",
        started.elapsed().as_millis()
    );
    let stop_on_shutdown = stop_tx.clone();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            () = shutdown => {},
            () = restart_watch.restart.requested() => {},
        }
        let _ = stop_on_shutdown.send(true);
    })
    .await?;
    let exit = if restart_state.restart.is_requested() {
        Exit::Restart
    } else {
        Exit::Stopped
    };
    let _ = stop_tx.send(true);
    schedulers.shutdown(std::time::Duration::from_secs(2)).await;
    restart_state.market.prices().stop_refreshes().await;
    // A background task can hold a connection past the last request: do not wait on it forever.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), db.close()).await;
    tracing::info!(
        "Picsou {}",
        if exit == Exit::Restart {
            "stopped for a restart"
        } else {
            "stopped"
        }
    );
    Ok(exit)
}

/// Connects to the database, applies the migrations and builds the state.
///
/// An archive import staged by an earlier run (`<data dir>/import-pending/`) is applied first,
/// before the database is opened; see `db::archive::apply_pending`.
pub async fn start(mut config: Config, clock: Arc<dyn Clock>) -> anyhow::Result<AppState> {
    let import = crate::db::archive::apply_pending(&config, clock.now()).await?;
    if matches!(import, Some(crate::db::archive::ImportOutcome::Done { .. })) {
        config.reload_crypto_key()?;
    }
    let db = crate::db::connect(&config.database).await?;
    let sq = db.clone();
    let applied = tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
        let applied = sq.migrate()?;
        sq.ensure_seeded()?;
        Ok(applied)
    })
    .await??;
    if applied > 0 {
        tracing::info!("Successfully applied {applied} SQLite migrations");
    }
    let replay_server = match config.replay_dir.clone() {
        Some(dir) if config.is_dev => {
            let server = crate::http::replay::ReplayServer::start(&dir).await?;
            config.apply_replay_base_url(server.base_url());
            Some(server)
        }
        _ => None,
    };
    let state = AppState::new(config, db, clock)?;
    state.set_replay_server(replay_server);
    state.set_archive_import_outcome(import);
    crate::setup_auth::setup::seed_from_environment(&state)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    crate::identity::on_startup(&state).await?;
    crate::admin::on_startup(&state).await?;
    crate::jobs::startup::on_startup_sync(&state).await?;
    let timing = state.clone();
    tokio::spawn(async move {
        timing.login_timing.hash().await;
    });
    Ok(state)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        drop(tokio::signal::ctrl_c().await);
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
