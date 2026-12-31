//! WiseClient: profiles, then the SAVINGS balances of each profile. Redirects are refused, bodies
//! are capped while they are read, and the token travels only in the Authorization header.

use std::time::Duration;

use http::header::{ACCEPT, AUTHORIZATION};

use super::json::{self, Profile};
use super::{MAX_TOKEN_CHARS, WiseJar};
use crate::ledger::sidecar::SidecarErrorCode;
use crate::ledger::sync_error::{SyncError, SyncErrorKind};
use crate::ledger::sync_values::java_trim;

const MAX_PROFILES_BODY: usize = 256_000;
const MAX_BALANCES_BODY: usize = 1_000_000;
const UNREACHABLE: &str = "Could not reach Wise. Try again in a moment.";

/// The client every Wise request goes through: no redirects, 10 s to connect, 30 s per request.
pub(super) fn http_client() -> reqwest::Client {
    crate::http::http_client_builder(Some(Duration::from_secs(30)))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .expect("the Wise HTTP client builds with the default TLS backend")
}

/// Every jar on every profile the token can read.
pub(super) async fn fetch_jars(
    http: &reqwest::Client,
    base_url: &str,
    api_token: &str,
) -> Result<Vec<WiseJar>, SyncError> {
    let authorization = format!("Bearer {}", require_token(api_token)?);
    let base_url = base_url.trim_end_matches('/');
    let profiles = json::profiles(
        &get(
            http,
            &format!("{base_url}/v2/profiles"),
            &authorization,
            MAX_PROFILES_BODY,
            "profiles",
        )
        .await?,
    )?;
    let mut jars = Vec::new();
    for profile in profiles {
        let Profile { id, .. } = profile;
        let body = get(
            http,
            &format!("{base_url}/v4/profiles/{id}/balances?types=SAVINGS"),
            &authorization,
            MAX_BALANCES_BODY,
            "balances",
        )
        .await?;
        jars.extend(json::jars(&body, profile)?);
    }
    Ok(jars)
}

/// A Wise personal token is a UUID. Anything outside letters, digits and dashes is refused before
/// it can reach a header, so a pasted value cannot inject a second header line.
pub(super) fn require_token(api_token: &str) -> Result<&str, SyncError> {
    let token = java_trim(api_token);
    if token.is_empty()
        || token.len() > MAX_TOKEN_CHARS
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(SyncError::with_code(
            "INVALID_TOKEN",
            "This does not look like a Wise API token. Copy it again from Wise.",
        ));
    }
    Ok(token)
}

fn unreachable() -> SyncError {
    SyncError::uncoded(UNREACHABLE).kind(SyncErrorKind::NETWORK)
}

async fn get(
    http: &reqwest::Client,
    url: &str,
    authorization: &str,
    max_body: usize,
    call: &str,
) -> Result<String, SyncError> {
    let response = http
        .get(url)
        .header(AUTHORIZATION, authorization)
        .header(ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = response.status().as_u16();
    // Read before the status is looked at, as Java's body handler does for every status.
    let body = read_bounded(response, max_body).await?;
    match status {
        401 => Err(SyncError::new(
            SidecarErrorCode::SessionExpired,
            "Wise refused the API token. It may have been revoked. Create a new token in Wise and connect again.",
        )),
        403 => Err(SyncError::new(
            SidecarErrorCode::SessionExpired,
            "Wise refused to share this data with the token. Create a read-only personal token in Wise and connect again.",
        )),
        429 => Err(SyncError::new(
            SidecarErrorCode::RateLimited,
            "Wise is limiting requests right now. Try again in a few minutes.",
        )),
        300..=399 => Err(SyncError::uncoded(
            "Wise redirected the request, which Picsou refuses.",
        )),
        200..=299 => Ok(body),
        _ => {
            tracing::warn!("Wise {call} request failed with HTTP {status}");
            Err(SyncError::uncoded(format!(
                "Wise could not complete the request (HTTP {status})."
            ))
            .kind(SyncErrorKind::of_status(status)))
        }
    }
}

/// BoundedUtf8Body: stops at max_body bytes, a lying Content-Length included.
async fn read_bounded(
    mut response: reqwest::Response,
    max_body: usize,
) -> Result<String, SyncError> {
    let too_large = || SyncError::uncoded("Wise returned a response that is too large.");
    if response
        .content_length()
        .is_some_and(|length| length > max_body as u64)
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unreachable())? {
        if body.len() + chunk.len() > max_body {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
