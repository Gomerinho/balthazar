//! Dev-only deterministic outbound HTTP replay server (`PICSOU_PROFILE=dev` + `PICSOU_REPLAY_DIR`).
//!
//! When enabled in `dev`, `app::start` boots an in-process `axum` server on `127.0.0.1:0` loaded
//! from JSON cassettes in `PICSOU_REPLAY_DIR`, rewrites configured upstream HTTP(S) base URLs to
//! `/__replay/<host>`, and registers a process-local `reqwest::Proxy` in [`crate::http::http_client_builder`]
//! so no outbound HTTP call can escape to the network. Completely inactive in production.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Clone)]
struct ActiveReplay {
    origin: String,
    port: u16,
}

static ACTIVE_REPLAY: RwLock<Option<ActiveReplay>> = RwLock::new(None);

/// Returns a `reqwest::Proxy` targeting the active dev replay server, or `None` when replay is
/// inactive (always `None` in production).
pub(crate) fn client_proxy() -> Option<reqwest::Proxy> {
    let active = ACTIVE_REPLAY
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()?;
    let port = active.port;
    let origin = active.origin;
    Some(reqwest::Proxy::custom(move |url| {
        if url.host_str() == Some("127.0.0.1") && url.port() == Some(port) {
            None
        } else {
            Some(origin.clone())
        }
    }))
}

fn register_active(origin: String, port: u16) {
    *ACTIVE_REPLAY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ActiveReplay { origin, port });
}

fn clear_active(port: u16) {
    let mut guard = ACTIVE_REPLAY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.as_ref().is_some_and(|a| a.port == port) {
        *guard = None;
    }
}

/// Running handle for the dev-only in-process HTTP replay server. Dropping it stops the server
/// and clears the process-local proxy registration.
pub struct ReplayServer {
    base_url: String,
    port: u16,
    shutdown: Option<oneshot::Sender<()>>,
}

impl ReplayServer {
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Loads every `*.json` cassette under `dir`, binds `127.0.0.1:0`, registers the proxy for
    /// [`crate::http::http_client_builder`], and spawns the replay server.
    pub async fn start(dir: &Path) -> anyhow::Result<Self> {
        let entries = load_cassettes(dir)?;
        let count = entries.len();
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| anyhow::anyhow!("cannot bind HTTP replay server: {e}"))?;
        let port = listener.local_addr()?.port();
        let base_url = format!("http://127.0.0.1:{port}");
        let state = Arc::new(ReplayState { entries });
        let router = Router::new().fallback(handle_replay).with_state(state);
        let (tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    drop(rx.await);
                })
                .await
            {
                tracing::warn!("Dev HTTP replay server exited with error: {err}");
            }
        });
        register_active(base_url.clone(), port);
        tracing::info!(
            entries = count,
            port,
            "Dev HTTP replay server listening on {base_url}"
        );
        Ok(Self {
            base_url,
            port,
            shutdown: Some(tx),
        })
    }
}

impl Drop for ReplayServer {
    fn drop(&mut self) {
        clear_active(self.port);
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

struct ReplayState {
    entries: Vec<CompiledEntry>,
}

struct CompiledEntry {
    method: String,
    host: String,
    path: String,
    path_prefix: bool,
    query: BTreeMap<String, String>,
    once: bool,
    used: AtomicBool,
    status: StatusCode,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Vec<u8>,
}

impl CompiledEntry {
    fn matches(
        &self,
        method: &Method,
        host: &str,
        path: &str,
        query_pairs: &[(String, String)],
    ) -> bool {
        if self.once && self.used.load(Ordering::Acquire) {
            return false;
        }
        if self.method != "*" && !self.method.eq_ignore_ascii_case(method.as_str()) {
            return false;
        }
        if !self.host.eq_ignore_ascii_case(host) {
            return false;
        }
        let path_ok = if self.path_prefix {
            path.starts_with(&self.path)
        } else {
            path == self.path
        };
        if !path_ok {
            return false;
        }
        for (k, v) in &self.query {
            if !query_pairs.iter().any(|(qk, qv)| qk == k && qv == v) {
                return false;
            }
        }
        if self.once {
            // Claim atomically so concurrent requests cannot match the same one-shot entry twice.
            return self
                .used
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok();
        }
        true
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CassetteFile {
    Wrapper { entries: Vec<CassetteEntry> },
    List(Vec<CassetteEntry>),
    Single(Box<CassetteEntry>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CassetteEntry {
    request: CassetteMatch,
    response: CassetteReply,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CassetteMatch {
    #[serde(default = "default_method")]
    method: String,
    host: String,
    path: String,
    #[serde(default)]
    path_prefix: bool,
    #[serde(default)]
    query: BTreeMap<String, String>,
    #[serde(default)]
    once: bool,
}

fn default_method() -> String {
    "GET".to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CassetteReply {
    #[serde(default = "default_status")]
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    body_text: Option<String>,
}

fn default_status() -> u16 {
    200
}

fn load_cassettes(dir: &Path) -> anyhow::Result<Vec<CompiledEntry>> {
    if !dir.is_dir() {
        anyhow::bail!(
            "PICSOU_REPLAY_DIR '{}' does not exist or is not a directory",
            dir.display()
        );
    }
    let mut files = Vec::new();
    collect_json_files(dir, &mut files)?;
    files.sort();
    let mut compiled = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("cannot read cassette '{}': {e}", path.display()))?;
        let parsed: CassetteFile = serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("invalid cassette JSON '{}': {e}", path.display()))?;
        let raw_entries = match parsed {
            CassetteFile::Wrapper { entries } | CassetteFile::List(entries) => entries,
            CassetteFile::Single(entry) => vec![*entry],
        };
        for (idx, raw) in raw_entries.into_iter().enumerate() {
            compiled.push(compile_entry(&path, idx, raw)?);
        }
    }
    Ok(compiled)
}

fn collect_json_files(dir: &Path, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(&path, out)?;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            out.push(path);
        }
    }
    Ok(())
}

fn compile_entry(file: &Path, idx: usize, raw: CassetteEntry) -> anyhow::Result<CompiledEntry> {
    let status = StatusCode::from_u16(raw.response.status).map_err(|_| {
        anyhow::anyhow!(
            "{} entry #{idx}: invalid HTTP status {}",
            file.display(),
            raw.response.status
        )
    })?;
    let mut headers = Vec::new();
    let mut has_content_type = false;
    for (k, v) in raw.response.headers {
        let name = HeaderName::from_bytes(k.as_bytes()).map_err(|_| {
            anyhow::anyhow!("{} entry #{idx}: invalid header name '{k}'", file.display())
        })?;
        let value = HeaderValue::from_str(&v).map_err(|_| {
            anyhow::anyhow!(
                "{} entry #{idx}: invalid header value for '{k}'",
                file.display()
            )
        })?;
        if name == header::CONTENT_TYPE {
            has_content_type = true;
        }
        headers.push((name, value));
    }
    let body = if let Some(text) = raw.response.body_text {
        if !has_content_type {
            headers.push((
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ));
        }
        text.into_bytes()
    } else if let Some(json_body) = raw.response.body {
        if !has_content_type {
            headers.push((
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ));
        }
        serde_json::to_vec(&json_body)?
    } else {
        Vec::new()
    };
    Ok(CompiledEntry {
        method: raw.request.method.trim().to_owned(),
        host: raw.request.host.trim().to_owned(),
        path: raw.request.path,
        path_prefix: raw.request.path_prefix,
        query: raw.request.query,
        once: raw.request.once,
        used: AtomicBool::new(false),
        status,
        headers,
        body,
    })
}

async fn handle_replay(State(state): State<Arc<ReplayState>>, request: Request) -> Response {
    let method = request.method().clone();
    if method == Method::CONNECT {
        tracing::warn!("HTTP replay blocked unrewritten HTTPS tunnel request");
        return unmatched_response(&method, "", "");
    }
    let uri = request.uri();
    let Some((host, path)) = extract_target(uri) else {
        tracing::warn!(method = %method, "HTTP replay received request without target host");
        return unmatched_response(&method, "", uri.path());
    };
    let query_pairs = parse_query_pairs(uri.query());
    for entry in &state.entries {
        if entry.matches(&method, &host, &path, &query_pairs) {
            let mut response = (entry.status, entry.body.clone()).into_response();
            let headers = response.headers_mut();
            for (name, value) in &entry.headers {
                headers.append(name.clone(), value.clone());
            }
            return response;
        }
    }
    tracing::warn!(
        method = %method,
        host = %host,
        path = %path,
        "HTTP replay unmatched request"
    );
    unmatched_response(&method, &host, &path)
}

fn extract_target(uri: &http::Uri) -> Option<(String, String)> {
    let raw_path = uri.path();
    if let Some(rest) = raw_path.strip_prefix("/__replay/") {
        let (host, tail) = match rest.split_once('/') {
            Some((h, t)) => (h, format!("/{t}")),
            None => (rest, "/".to_owned()),
        };
        if host.is_empty() {
            return None;
        }
        return Some((host.to_owned(), crate::http::decoded_path(&tail)));
    }
    let host = uri.host()?;
    let authority = match uri.port_u16() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    Some((authority, crate::http::decoded_path(raw_path)))
}

fn parse_query_pairs(query: Option<&str>) -> Vec<(String, String)> {
    let Some(query) = query else {
        return Vec::new();
    };
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn unmatched_response(method: &Method, host: &str, path: &str) -> Response {
    let payload = json!({
        "error": "replay_unmatched",
        "method": method.as_str(),
        "host": host,
        "path": path,
    });
    let body = serde_json::to_vec(&payload).unwrap_or_default();
    let mut response = (StatusCode::BAD_GATEWAY, body).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}
