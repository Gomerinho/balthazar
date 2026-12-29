//! Interactive Brokers Flex sync: IbkrController, IbkrSyncService, IbkrFlexClient,
//! IbkrStatusWriter and the ibkr_connection repository.

pub mod connection;
mod flex;
mod handlers;
pub mod response;
mod service;
mod xml;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;

pub use self::service::resync_reporting;
use crate::error::AppError;
use crate::http::routes::Routes;

/// The SourceSyncResult source name of this connector.
pub const SOURCE: &str = "ibkr";

/// IBKR's process state, held as state.sync.ibkr.
#[derive(Default)]
pub struct Hooks {
    /// The (connection, credentials generation) pairs whose trade history is being imported in
    /// the background.
    pub history_running: Arc<Mutex<HashSet<(i64, i32)>>>,
}

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/ibkr/connect", handlers::connect)
        .get("/api/ibkr/status", handlers::status)
        .post("/api/ibkr/sync", handlers::sync)
        .delete("/api/ibkr/connection", handlers::clear_connection);
}

/// The code of a refused Flex token (expired or invalid): the member must paste a new one.
const SESSION_EXPIRED: &str = "SESSION_EXPIRED";

/// A SyncException: 422 with the message as detail and no code, except a refused token.
fn sync_error(detail: impl Into<String>) -> AppError {
    AppError::status(StatusCode::UNPROCESSABLE_ENTITY, detail)
}

/// A SyncException only a new token clears (IBKR refused it): coded SESSION_EXPIRED, and the
/// connection is marked REAUTH_REQUIRED.
fn session_expired(detail: impl Into<String>) -> AppError {
    AppError::coded(StatusCode::UNPROCESSABLE_ENTITY, SESSION_EXPIRED, detail)
}

/// The code and message of a SyncException, None for any other failure.
fn sync_error_message(error: &AppError) -> Option<(Option<&str>, &str)> {
    match error {
        AppError::Status { status, detail } if *status == StatusCode::UNPROCESSABLE_ENTITY => {
            Some((None, detail))
        }
        AppError::Coded {
            status,
            code,
            detail,
        } if *status == StatusCode::UNPROCESSABLE_ENTITY && code == SESSION_EXPIRED => {
            Some((Some(code), detail))
        }
        _ => None,
    }
}

/// An IBKR account id for the logs: its last three characters only.
fn masked_account(account_id: &str) -> String {
    let chars: Vec<char> = account_id.chars().collect();
    let visible: String = chars[chars.len().saturating_sub(3)..].iter().collect();
    format!("***{visible}")
}
