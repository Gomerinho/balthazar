//! The admin instance check. The session counts and the probes of the sidecars in use share one
//! 3 s deadline (2 s per probe); a failed probe is data, never an error response.

use std::time::Duration;

use axum::extract::State;
use serde::Serialize;
use serde_json::Value;

use crate::AppState;
use crate::auth::settings;
use crate::connectors::registry::{self, Sessions};
use crate::error::AppResult;
use crate::http::body::read_capped_json;
use crate::ledger::sidecar::SidecarBank;
use crate::single_flight::SingleFlight;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// A `/health` answer is a few fields.
const MAX_HEALTH_BYTES: usize = 64 * 1024;
const OVERALL_DEADLINE: Duration = Duration::from_secs(3);

/// The one-count-at-a-time flag.
#[derive(Default)]
pub struct Cache {
    counting: SingleFlight,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum IssueCode {
    SidecarUnreachable,
    SidecarOutdated,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SidecarIssue {
    code: IssueCode,
    sidecar: &'static str,
    /// Always present, null when no base is declared.
    expected_base: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceStatusResponse {
    issues: Vec<SidecarIssue>,
}

async fn session_count(state: &AppState, bank: SidecarBank, sessions: Sessions) -> i64 {
    let result = match sessions {
        Sessions::Shared(_) => {
            crate::db::query_scalar::<i64>(crate::db::sql_any_member!(
                "SELECT count(*) FROM sidecar_session WHERE bank = ?1"
            ))
            .bind(bank.as_str())
            .fetch_one(&state.db)
            .await
        }
        Sessions::Table { count } => {
            // allowed(unchecked-sql): the registry writes each of these with `sql_any_member!`
            crate::db::query_scalar::<i64>(count)
                .fetch_one(&state.db)
                .await
        }
    };
    result.unwrap_or_else(|e| {
        tracing::warn!("instance-status.sidecar.count_failed err={e}");
        0
    })
}

async fn sidecar_url(state: &AppState, name: &str) -> String {
    let configured = state.config.sidecars.get(name).cloned().unwrap_or_default();
    if name == SidecarBank::Bourso.service_name() {
        return settings::read(state, settings::BOURSO_AUTH_URL)
            .await
            .ok()
            .flatten()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(configured);
    }
    configured
}

/// Evaluates a sidecar `/health` JSON body against the expected shared Docker base image.
fn health_issue(
    body: Option<&Value>,
    name: &'static str,
    expected: &'static str,
) -> Option<SidecarIssue> {
    let base = body
        .and_then(|v| {
            v.get("base")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_owned())
        })
        .filter(|s| !s.is_empty());
    (base.as_deref() != Some(expected)).then_some(SidecarIssue {
        code: IssueCode::SidecarOutdated,
        sidecar: name,
        expected_base: Some(expected),
    })
}

/// One in-use sidecar's health: unreachable, a non-2xx, or a base image other than expected.
async fn probe(
    state: &AppState,
    name: &'static str,
    expected: &'static str,
) -> Option<SidecarIssue> {
    let issue = |code| SidecarIssue {
        code,
        sidecar: name,
        expected_base: Some(expected),
    };
    let url = sidecar_url(state, name).await;
    if url.trim().is_empty() {
        return Some(issue(IssueCode::SidecarUnreachable));
    }
    if crate::config::is_native_url(&url) {
        return state
            .connectors
            .native
            .resolve(name, &url)
            .is_none()
            .then(|| issue(IssueCode::SidecarUnreachable));
    }
    let client = crate::http::http_client_builder(Some(PROBE_TIMEOUT))
        .connect_timeout(PROBE_TIMEOUT)
        .build()
        .expect("a client without a proxy or a certificate to read");
    let health = format!("{}/health", url.trim().trim_end_matches('/'));
    match client.get(&health).send().await {
        Ok(response) if response.status().is_success() => {
            let body = read_capped_json::<Value>(response, MAX_HEALTH_BYTES).await;
            health_issue(body.as_ref(), name, expected)
        }
        Ok(response) => {
            tracing::info!(
                "instance-status.sidecar.unreachable name={name} status={}",
                response.status().as_u16()
            );
            Some(issue(IssueCode::SidecarUnreachable))
        }
        Err(e) => {
            tracing::info!(
                "instance-status.sidecar.unreachable name={name} err={}",
                e.without_url()
            );
            Some(issue(IssueCode::SidecarUnreachable))
        }
    }
}

async fn probe_in_use(state: &AppState) -> Vec<SidecarIssue> {
    let cache = &state.admin.status;
    let Some(counting) = cache.counting.try_enter() else {
        tracing::info!("instance-status.counts.busy");
        return Vec::new();
    };
    let mut in_use = Vec::new();
    for &bank in SidecarBank::ALL {
        let connector = registry::connector(bank);
        let Some(base) = connector.image else {
            continue;
        };
        if session_count(state, bank, connector.sessions).await > 0 {
            in_use.push((bank.service_name(), base));
        }
    }
    drop(counting);
    let probes = in_use
        .into_iter()
        .map(|(name, base)| probe(state, name, base));
    let mut issues: Vec<SidecarIssue> = futures::future::join_all(probes)
        .await
        .into_iter()
        .flatten()
        .collect();
    issues.sort_by(|a, b| a.sidecar.cmp(b.sidecar));
    issues
}

pub async fn instance_status(
    State(state): State<AppState>,
) -> AppResult<axum::Json<InstanceStatusResponse>> {
    let issues = tokio::time::timeout(OVERALL_DEADLINE, probe_in_use(&state)).await;
    Ok(axum::Json(InstanceStatusResponse {
        issues: issues.unwrap_or_default(),
    }))
}
