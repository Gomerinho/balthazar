//! Louve Invest over its official MCP server and OAuth 2.1 (no sidecar): LouveController,
//! LouveSyncService, the OAuth and MCP clients, the portfolio mapper and the client registry.
//!
//! Entry points for the scheduler and the member sync: service::resync_reporting (source
//! "louve") and service::sync; for an account deletion, service::delete_connection_in.

mod adapter;
mod codes;
mod controller;
mod mapper;
mod mcp;
mod oauth;
mod registry;
mod repo;
pub mod service;
mod transport;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::db::Db;

pub use registry::{AppSettingTable, ClientSettings};
pub use service::resync_reporting;

use crate::http::routes::Routes;
use crate::ledger::sidecar::SidecarErrorCode;
use crate::ledger::sync_error::{SyncError, SyncErrorKind};

fn format_changed(message: impl Into<String>) -> SyncError {
    SyncError::new(SidecarErrorCode::UpstreamFormatChanged, message)
}

fn unavailable() -> SyncError {
    SyncError::new(
        SidecarErrorCode::UpstreamUnavailable,
        "Louve Invest is temporarily unavailable",
    )
    .kind(SyncErrorKind::NETWORK)
}

fn rate_limited() -> SyncError {
    SyncError::new(
        SidecarErrorCode::RateLimited,
        "Louve Invest is limiting requests, try again later",
    )
}

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/louve/auth/start", controller::start)
        .post("/api/louve/auth/complete", controller::complete)
        .post("/api/louve/sync", controller::sync)
        .get("/api/louve/status", controller::status)
        .delete("/api/louve/connection", controller::disconnect);
}

/// Louve's plug-in state in AppState (state.sync.louve).
pub struct Hooks {
    /// The app_setting rows of the client registrations.
    pub settings: Arc<dyn ClientSettings>,
    /// Redirects refused, 2 MB bodies: never state.http, which follows redirects.
    http: reqwest::Client,
    /// LouveClientRegistry's synchronized methods.
    registry_lock: tokio::sync::Mutex<()>,
    /// Per-member refresh mutexes so concurrent token refreshes serialize cleanly without holding
    /// a DB transaction (or SQLite's global `writer_gate`) across external HTTP calls.
    refresh_locks: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

impl Hooks {
    pub fn new(db: Db) -> Self {
        Self {
            settings: Arc::new(AppSettingTable::new(db)),
            http: transport::client(),
            registry_lock: tokio::sync::Mutex::new(()),
            refresh_locks: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn refresh_lock(&self, member_id: i64) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .refresh_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            locks
                .entry(member_id)
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }
}
