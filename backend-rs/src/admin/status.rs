//! The admin instance check. The session counts and the probes of the sidecars in use share one
//! 3 s deadline (2 s per probe); a failed probe is data, never an error response.

use std::time::Duration;

use axum::extract::State;
use serde::Serialize;
use serde_json::Value;

use crate::AppState;
use crate::error::AppResult;
use crate::setup_auth::settings;
use crate::single_flight::SingleFlight;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const OVERALL_DEADLINE: Duration = Duration::from_secs(3);
const BASE_PYTHON: &str = "sidecar-python";
const BASE_CHROMIUM: &str = "sidecar-chromium";
const BASE_CAMOUFOX: &str = "sidecar-camoufox";

/// How a sidecar's sessions are counted: rows of sidecar_session for a bank, or a table.
#[derive(Clone, Copy)]
enum Sessions {
    Bank(&'static str),
    Table(&'static str),
}

/// The sidecar registry: name, expected base image, where its sessions live.
const SIDECARS: &[(&str, &str, Sessions)] = &[
    ("bourso-auth", BASE_PYTHON, Sessions::Bank("BOURSO")),
    (
        "premiere-brique-auth",
        BASE_CAMOUFOX,
        Sessions::Bank("PREMIERE_BRIQUE"),
    ),
    ("cmes-auth", BASE_PYTHON, Sessions::Bank("CMES")),
    ("cic-auth", BASE_PYTHON, Sessions::Bank("CIC")),
    ("natixis-auth", BASE_PYTHON, Sessions::Bank("NATIXIS")),
    (
        "degiro-auth",
        BASE_PYTHON,
        Sessions::Table("degiro_session"),
    ),
    ("tr-auth", BASE_CHROMIUM, Sessions::Bank("TRADE_REPUBLIC")),
    (
        "caisse-epargne-auth",
        BASE_CHROMIUM,
        Sessions::Bank("CAISSE_EPARGNE"),
    ),
    (
        "banque-populaire-auth",
        BASE_CHROMIUM,
        Sessions::Bank("BANQUE_POPULAIRE"),
    ),
    (
        "bourse-direct-auth",
        BASE_CHROMIUM,
        Sessions::Bank("BOURSE_DIRECT"),
    ),
    ("amundi-auth", BASE_CHROMIUM, Sessions::Bank("AMUNDI")),
    ("fortuneo-auth", BASE_CHROMIUM, Sessions::Bank("FORTUNEO")),
    ("corum-auth", BASE_CHROMIUM, Sessions::Bank("CORUM")),
    ("lbp-auth", BASE_CHROMIUM, Sessions::Table("lbp_session")),
    ("amex-auth", BASE_PYTHON, Sessions::Bank("AMEX")),
    ("bnp-auth", BASE_CAMOUFOX, Sessions::Bank("BNP")),
    ("bricks-auth", BASE_CAMOUFOX, Sessions::Bank("BRICKS")),
    (
        "revolut-auth",
        BASE_PYTHON,
        Sessions::Table("revolut_session"),
    ),
];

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

async fn session_count(state: &AppState, sessions: Sessions) -> i64 {
    let result = match sessions {
        Sessions::Bank(bank) => {
            crate::db::query_scalar::<i64>(crate::db::sql!(
                "SELECT count(*) FROM sidecar_session WHERE bank = ?1"
            ))
            .bind(bank)
            .fetch_one(&state.db)
            .await
        }
        Sessions::Table(table) => {
            crate::db::query_scalar::<i64>(&format!("SELECT count(*) FROM {table}"))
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
    if name == "bourso-auth" {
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
    if crate::native_sidecars::is_native_url(&url) {
        return state
            .connectors
            .native
            .resolve(name, &url)
            .is_none()
            .then(|| issue(IssueCode::SidecarUnreachable));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(PROBE_TIMEOUT)
        .timeout(PROBE_TIMEOUT)
        .build()
        .ok()?;
    let health = format!("{}/health", url.trim().trim_end_matches('/'));
    match client.get(&health).send().await {
        Ok(response) if response.status().is_success() => {
            let body = response.json::<Value>().await.ok();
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
    for (name, base, sessions) in SIDECARS {
        if session_count(state, *sessions).await > 0 {
            in_use.push((*name, *base));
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
