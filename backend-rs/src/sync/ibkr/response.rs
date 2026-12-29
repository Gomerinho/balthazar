//! The JSON body of the IBKR connection endpoint: IbkrConnectionStatusResponse.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_with::skip_serializing_none;

#[skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IbkrConnectionStatusResponse {
    pub connected: bool,
    pub connection_id: Option<i64>,
    pub status: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub masked_token: Option<String>,
}
