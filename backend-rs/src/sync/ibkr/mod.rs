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

pub use self::service::resync_reporting;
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

/// An IBKR account id for the logs: its last three characters only.
fn masked_account(account_id: &str) -> String {
    let chars: Vec<char> = account_id.chars().collect();
    let visible: String = chars[chars.len().saturating_sub(3)..].iter().collect();
    format!("***{visible}")
}
