//! Crypto exchanges: CryptoExchangeController, CryptoExchangeSyncService and the exchange
//! adapters (Binance, Kraken, Meria, OKX).

mod binance;
mod kraken;
mod meria;
pub mod model;
mod okx;
pub mod port;
pub mod service;
mod store;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub use service::{
    SuppliedCredentials, add_exchange, delete_connection, get_status, remove_exchange,
    resync_all_reporting, sync,
};

use self::model::ExchangeType;
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::json::{Errors, Json, Path, Validate};
use crate::http::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/crypto/exchange", add)
        .post("/api/crypto/exchange/{id}/sync", sync_one)
        .get("/api/crypto/exchange/status", status)
        .delete("/api/crypto/exchange/{id}", remove);
}

/// The exchange sync's own state, held as state.sync.exchanges.
pub struct Hooks {
    /// For the exchanges but OKX. It refuses redirects: `state.http` follows them, and would hand the API
    /// key to another host.
    http: reqwest::Client,
    /// OKX's own client: it refuses redirects, so the signed headers never leave the selected
    /// regional host, and it never retries.
    okx_http: reqwest::Client,
}

impl Hooks {
    pub fn new() -> Self {
        Self {
            http: crate::http::http_client_builder(None)
                .user_agent(crate::http::APP_USER_AGENT)
                .connect_timeout(crate::http::CONNECT_TIMEOUT)
                .build()
                .expect("the exchange HTTP client builds with the default TLS backend"),
            okx_http: okx::http_client(),
        }
    }
}

impl Default for Hooks {
    fn default() -> Self {
        Self::new()
    }
}

/// Jackson's String coercion: a number or boolean reads as its text.
fn lenient_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    use serde::de::Error;
    port::scalar_text(&Value::deserialize(deserializer)?)
        .map_err(|()| D::Error::custom("not a string"))
}

/// AddExchangeRequest. Its Debug never shows the credentials, nor do validation errors.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddExchangeRequest {
    #[serde(default, rename = "type")]
    exchange_type: Option<ExchangeType>,
    #[serde(default, deserialize_with = "lenient_string")]
    api_key: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    api_secret: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    api_passphrase: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    region: Option<String>,
}

impl std::fmt::Debug for AddExchangeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "AddExchangeRequest[type={:?}, credentials=redacted]",
            self.exchange_type
        )
    }
}

impl Validate for AddExchangeRequest {
    // No @NotBlank on apiKey: the service's 400 carries a detail the frontend shows.
    fn validate(&self, errors: &mut Errors) {
        errors
            .not_null("type", self.exchange_type.as_ref())
            .size("apiKey", self.api_key.as_deref(), 0, 200)
            .size("apiSecret", self.api_secret.as_deref(), 0, 300)
            .size("apiPassphrase", self.api_passphrase.as_deref(), 0, 200)
            .size("region", self.region.as_deref(), 0, 20);
    }
}

#[tracing::instrument(name = "sync", skip_all, fields(connector = "crypto-exchanges", member_id = auth.member_id))]
async fn add(
    State(state): State<AppState>,
    auth: Auth,
    Json(request): Json<AddExchangeRequest>,
) -> AppResult<Response> {
    let Some(exchange) = request.exchange_type else {
        return Err(crate::error::AppError::BadRequest(
            "An exchange type is required.".into(),
        ));
    };
    let supplied = SuppliedCredentials {
        api_key: request.api_key,
        api_secret: request.api_secret,
        api_passphrase: request.api_passphrase,
        region: request.region,
    };
    let account = add_exchange(&state, exchange, supplied, auth.member_id).await?;
    Ok(axum::Json(account).into_response())
}

#[tracing::instrument(name = "sync", skip_all, fields(connector = "crypto-exchanges", member_id = auth.member_id))]
async fn sync_one(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let account = sync(&state, id, auth.member_id).await?;
    Ok(axum::Json(account).into_response())
}

async fn status(State(state): State<AppState>, auth: Auth) -> AppResult<Response> {
    Ok(axum::Json(get_status(&state, auth.member_id).await?).into_response())
}

async fn remove(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    remove_exchange(&state, id, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
