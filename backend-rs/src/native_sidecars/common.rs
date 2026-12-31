//! Shared building blocks for native Rust HTTP sidecars:
//! - In-memory `PendingStore<T>` for MFA attempts parked between `/initiate` and `/complete`.
//! - Inspectable `MemoryCookieJar` implementing `reqwest::cookie::CookieStore` with exact
//!   `{"cookies": [...]}` JSON serialization matching the Python sidecars.
//! - HTML entity decoding, text extraction, and same-origin redirect validation.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use http::{HeaderValue, StatusCode};
use reqwest::cookie::CookieStore;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};
use url::Url;

use super::NativeSidecarError;
use crate::clock::{Clock, SystemClock};

// ─── Pending second-factor store ────────────────────────────────────────────

struct PendingEntry<T> {
    value: T,
    created_at: DateTime<Utc>,
}

/// A taken pending entry paired with its original creation timestamp so callers can re-park it
/// after a rejected OTP without extending its TTL.
pub struct PendingLease<T> {
    pub value: T,
    created_at: DateTime<Utc>,
}

struct PendingMap<T> {
    entries: HashMap<String, PendingEntry<T>>,
    /// The attempts out on a lease, with their creation times. A lease missing here was cancelled
    /// while its code was being checked, so it is not parked again.
    leased: HashMap<String, DateTime<Utc>>,
    sweeper_active: bool,
}

impl<T> PendingMap<T> {
    fn sweep(&mut self, now: DateTime<Utc>, ttl: Duration) {
        self.entries
            .retain(|_, entry| is_live(now, entry.created_at, ttl));
        self.leased
            .retain(|_, created_at| is_live(now, *created_at, ttl));
    }
}

/// Thread-safe in-memory store for pending authentication attempts between `/initiate` and `/complete`.
pub struct PendingStore<T: Send + 'static> {
    ttl: Duration,
    max_size: Option<usize>,
    clock: Arc<dyn Clock>,
    state: Arc<Mutex<PendingMap<T>>>,
    wake: Arc<Notify>,
}

impl<T: Send + 'static> Drop for PendingStore<T> {
    fn drop(&mut self) {
        self.wake.notify_one();
    }
}

fn is_live(now: DateTime<Utc>, created_at: DateTime<Utc>, ttl: Duration) -> bool {
    let ttl = chrono::Duration::from_std(ttl).unwrap_or(chrono::Duration::MAX);
    now - created_at < ttl
}

impl<T: Send + 'static> PendingStore<T> {
    pub fn new(ttl: Duration, max_size: Option<usize>) -> Self {
        Self::with_clock(ttl, max_size, Arc::new(SystemClock))
    }

    pub fn with_clock(ttl: Duration, max_size: Option<usize>, clock: Arc<dyn Clock>) -> Self {
        Self {
            ttl,
            max_size,
            clock,
            state: Arc::new(Mutex::new(PendingMap {
                entries: HashMap::new(),
                leased: HashMap::new(),
                sweeper_active: false,
            })),
            wake: Arc::new(Notify::new()),
        }
    }

    fn spawn_sweeper_if_needed(&self, map: &mut PendingMap<T>) {
        if map.sweeper_active || map.entries.is_empty() {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        map.sweeper_active = true;
        let weak = Arc::downgrade(&self.state);
        let wake = self.wake.clone();
        let clock = self.clock.clone();
        let ttl = self.ttl;
        let ttl_chrono = chrono::Duration::from_std(ttl).unwrap_or(chrono::Duration::MAX);
        tokio::spawn(async move {
            loop {
                let next_sleep = {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let mut guard = state.lock().await;
                    let now = clock.now();
                    guard.sweep(now, ttl);
                    let earliest = guard
                        .entries
                        .values()
                        .map(|entry| {
                            let remaining = ttl_chrono - (now - entry.created_at);
                            remaining.to_std().unwrap_or(Duration::ZERO)
                        })
                        .min();
                    if let Some(dur) = earliest {
                        dur.max(Duration::from_millis(1))
                    } else {
                        guard.sweeper_active = false;
                        return;
                    }
                };
                tokio::select! {
                    () = tokio::time::sleep(next_sleep) => {}
                    () = wake.notified() => {}
                }
            }
        });
    }

    pub async fn expire(&self) {
        let now = self.clock.now();
        let mut guard = self.state.lock().await;
        guard.sweep(now, self.ttl);
    }

    pub async fn put(&self, process_id: String, value: T) -> bool {
        let now = self.clock.now();
        let mut guard = self.state.lock().await;
        guard.sweep(now, self.ttl);
        if let Some(max) = self.max_size
            && guard.entries.len() >= max
            && !guard.entries.contains_key(&process_id)
        {
            return false;
        }
        let created_at = guard
            .entries
            .get(&process_id)
            .map_or(now, |existing| existing.created_at);
        guard
            .entries
            .insert(process_id, PendingEntry { value, created_at });
        self.spawn_sweeper_if_needed(&mut guard);
        true
    }

    pub async fn put_or_err(
        &self,
        process_id: String,
        value: T,
        detail: &str,
    ) -> Result<(), NativeSidecarError> {
        if self.put(process_id, value).await {
            Ok(())
        } else {
            Err(NativeSidecarError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                detail,
            ))
        }
    }

    pub async fn take_lease(&self, process_id: &str) -> Option<PendingLease<T>> {
        let mut guard = self.state.lock().await;
        let entry = guard.entries.remove(process_id)?;
        if !is_live(self.clock.now(), entry.created_at, self.ttl) {
            return None;
        }
        guard.leased.insert(process_id.to_owned(), entry.created_at);
        Some(PendingLease {
            value: entry.value,
            created_at: entry.created_at,
        })
    }

    pub async fn take(&self, process_id: &str) -> Option<T> {
        self.take_lease(process_id).await.map(|lease| lease.value)
    }

    /// Ends an attempt, parked or out on a lease: a lease cancelled here is not parked again.
    pub async fn cancel(&self, process_id: &str) {
        let mut guard = self.state.lock().await;
        guard.leased.remove(process_id);
        let entry = guard.entries.remove(process_id);
        drop(guard);
        drop(entry);
    }

    /// Only a live lease nobody cancelled can be retried. Time spent verifying a code, including waiting for
    /// the store lock, counts against the original deadline.
    pub async fn repark_or_err(
        &self,
        process_id: String,
        lease: PendingLease<T>,
        detail: &str,
    ) -> Result<(), NativeSidecarError> {
        let mut guard = self.state.lock().await;
        let now = self.clock.now();
        let cancelled = guard.leased.remove(&process_id).is_none();
        if cancelled || !is_live(now, lease.created_at, self.ttl) {
            return Err(NativeSidecarError::new(
                StatusCode::GONE,
                "AUTH_ATTEMPT_EXPIRED",
            ));
        }
        guard.sweep(now, self.ttl);
        if let Some(max) = self.max_size
            && guard.entries.len() >= max
            && !guard.entries.contains_key(&process_id)
        {
            return Err(NativeSidecarError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                detail,
            ));
        }
        guard.entries.insert(
            process_id,
            PendingEntry {
                value: lease.value,
                created_at: lease.created_at,
            },
        );
        if guard.sweeper_active {
            self.wake.notify_one();
        } else {
            self.spawn_sweeper_if_needed(&mut guard);
        }
        Ok(())
    }
}

// ─── Inspectable cookie jar ─────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
}

#[derive(Default)]
pub struct MemoryCookieJar {
    cookies: RwLock<Vec<StoredCookie>>,
}

impl MemoryCookieJar {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set(&self, name: impl Into<String>, value: impl Into<String>, domain: &str, path: &str) {
        let name = name.into();
        let value = value.into();
        let domain = normalize_domain(domain);
        let path = if path.is_empty() {
            "/".to_owned()
        } else {
            path.to_owned()
        };
        let mut guard = self.cookies.write().expect("cookie jar lock poisoned");
        if let Some(existing) = guard
            .iter_mut()
            .find(|c| c.name == name && c.domain.eq_ignore_ascii_case(&domain) && c.path == path)
        {
            existing.value = value;
        } else {
            guard.push(StoredCookie {
                name,
                value,
                domain,
                path,
            });
        }
    }

    pub fn remove(&self, name: &str, domain: &str, path: &str) {
        let domain = normalize_domain(domain);
        let path = if path.is_empty() { "/" } else { path };
        let mut guard = self.cookies.write().expect("cookie jar lock poisoned");
        guard.retain(|c| {
            !(c.name == name && c.domain.eq_ignore_ascii_case(&domain) && c.path == path)
        });
    }

    pub fn has_cookie(&self, name: &str) -> bool {
        let guard = self.cookies.read().expect("cookie jar lock poisoned");
        guard.iter().any(|c| c.name == name)
    }

    pub fn get_case_insensitive(&self, name: &str) -> Option<String> {
        let guard = self.cookies.read().expect("cookie jar lock poisoned");
        guard
            .iter()
            .rev()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.value.clone())
    }

    pub fn snapshot(&self) -> Vec<StoredCookie> {
        self.cookies
            .read()
            .expect("cookie jar lock poisoned")
            .clone()
    }

    pub fn serialize_json(&self) -> String {
        let guard = self.cookies.read().expect("cookie jar lock poisoned");
        serde_json::to_string(&serde_json::json!({ "cookies": &*guard }))
            .expect("serializing cookies cannot fail")
    }

    pub fn decode_json(
        raw: &str,
        bad_detail: &str,
    ) -> Result<Vec<StoredCookie>, NativeSidecarError> {
        let bad = || NativeSidecarError::new(StatusCode::BAD_REQUEST, bad_detail);
        let decoded: serde_json::Value = serde_json::from_str(raw).map_err(|_| bad())?;
        let arr = decoded
            .as_object()
            .and_then(|obj| obj.get("cookies"))
            .and_then(serde_json::Value::as_array)
            .filter(|a| !a.is_empty())
            .ok_or_else(bad)?;

        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let obj = item.as_object().ok_or_else(bad)?;
            let name = obj
                .get("name")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(bad)?;
            let value = match obj.get("value") {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(serde_json::Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            let domain = obj
                .get("domain")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let path = obj
                .get("path")
                .and_then(serde_json::Value::as_str)
                .filter(|p| !p.is_empty())
                .unwrap_or("/")
                .to_owned();
            out.push(StoredCookie {
                name: name.to_owned(),
                value,
                domain,
                path,
            });
        }
        Ok(out)
    }

    pub fn restore_json(&self, raw: &str, bad_detail: &str) -> Result<(), NativeSidecarError> {
        let cookies = Self::decode_json(raw, bad_detail)?;
        for cookie in cookies {
            self.set(cookie.name, cookie.value, &cookie.domain, &cookie.path);
        }
        Ok(())
    }

    /// Restores cookies from a previous session, optionally filtering by cookie name.
    /// Returns whether `trust_cookie` was present in the decoded list.
    /// Malformed input is ignored so it never blocks a fresh login.
    pub fn restore_previous(
        &self,
        raw: Option<&str>,
        allowed: Option<&[&str]>,
        trust_cookie: &str,
    ) -> bool {
        let Some(raw) = raw.filter(|s| !s.is_empty()) else {
            return false;
        };
        let Ok(cookies) = Self::decode_json(raw, "INVALID_DATA") else {
            return false;
        };
        let mut trusted = false;
        for cookie in cookies {
            if cookie.name == trust_cookie {
                trusted = true;
            }
            if allowed.is_none_or(|list| list.contains(&cookie.name.as_str())) {
                self.set(cookie.name, cookie.value, &cookie.domain, &cookie.path);
            }
        }
        trusted
    }
}

fn normalize_domain(domain: &str) -> String {
    domain.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn default_cookie_path(url: &Url) -> String {
    let path = url.path();
    if !path.starts_with('/') {
        return "/".to_owned();
    }
    match path.rsplit_once('/') {
        Some((folder, _)) if !folder.is_empty() => folder.to_owned(),
        _ => "/".to_owned(),
    }
}

fn domain_matches(cookie_domain: &str, req_host: &str) -> bool {
    if cookie_domain.is_empty() {
        return true;
    }
    let host = req_host.to_ascii_lowercase();
    let domain = normalize_domain(cookie_domain);
    if host == domain {
        return true;
    }
    host.ends_with(&format!(".{domain}"))
}

fn path_matches(cookie_path: &str, req_path: &str) -> bool {
    if cookie_path.is_empty() || cookie_path == "/" {
        return true;
    }
    if req_path == cookie_path {
        return true;
    }
    if let Some(rest) = req_path.strip_prefix(cookie_path) {
        cookie_path.ends_with('/') || rest.starts_with('/')
    } else {
        false
    }
}

impl CookieStore for MemoryCookieJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let req_host = url.host_str().unwrap_or("");
        for header in cookie_headers {
            let Ok(raw) = header.to_str() else {
                continue;
            };
            let mut parts = raw.split(';');
            let Some(name_value) = parts.next() else {
                continue;
            };
            let Some((name, value)) = name_value.split_once('=') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let value = value.trim();
            let mut domain = req_host.to_owned();
            let mut path = default_cookie_path(url);
            let mut expired = false;

            for attr in parts {
                let attr = attr.trim();
                if let Some((k, v)) = attr.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    if k.eq_ignore_ascii_case("domain") && !v.is_empty() {
                        let candidate = normalize_domain(v);
                        if domain_matches(&candidate, req_host) {
                            domain = candidate;
                        }
                    } else if k.eq_ignore_ascii_case("path") && v.starts_with('/') {
                        path = v.to_owned();
                    } else if k.eq_ignore_ascii_case("max-age")
                        && v.parse::<i64>().is_ok_and(|secs| secs <= 0)
                    {
                        expired = true;
                    } else if k.eq_ignore_ascii_case("expires")
                        && let Ok(parsed) = httpdate::parse_http_date(v)
                        && parsed <= std::time::SystemTime::from(SystemClock.now())
                    {
                        expired = true;
                    }
                }
            }

            if expired {
                self.remove(name, &domain, &path);
            } else {
                self.set(name, value, &domain, &path);
            }
        }
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let req_host = url.host_str().unwrap_or("");
        let req_path = url.path();
        let guard = self.cookies.read().expect("cookie jar lock poisoned");
        let pairs: Vec<String> = guard
            .iter()
            .filter(|c| domain_matches(&c.domain, req_host) && path_matches(&c.path, req_path))
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if pairs.is_empty() {
            None
        } else {
            HeaderValue::from_str(&pairs.join("; ")).ok()
        }
    }
}

// ─── URL origin & redirect safety ───────────────────────────────────────────

pub fn normalize_base_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_owned()
}

/// Resolves `target` relative to `current` and verifies it stays on the exact same
/// scheme, host, and port as `base` with no embedded credentials.
pub fn same_origin_url(base: &Url, current: &Url, target: &str) -> Option<Url> {
    let resolved = current.join(target).ok()?;
    if resolved.scheme() != base.scheme() {
        return None;
    }
    if resolved.host_str() != base.host_str() {
        return None;
    }
    if resolved.port_or_known_default() != base.port_or_known_default() {
        return None;
    }
    if !resolved.username().is_empty() || resolved.password().is_some() {
        return None;
    }
    Some(resolved)
}

// ─── HTML entity decoding and text extraction ───────────────────────────────

/// Decodes numeric (`&#233;`, `&#xE9;`) and common HTML named entities.
pub fn unescape_html(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, entity)) = rest.split_once('&') {
        out.push_str(before);
        if let Some((decoded, after)) = decode_entity(entity) {
            out.push_str(&decoded);
            rest = after;
        } else {
            out.push('&');
            rest = entity;
        }
    }
    out.push_str(rest);
    out
}

/// The character an entity stands for and what follows it, from the text after its `&`.
fn decode_entity(rest: &str) -> Option<(String, &str)> {
    // An entity name has at most 16 characters: the `;` is never looked for further, so a page of
    // bare `&` is decoded in linear time.
    let semi = rest
        .bytes()
        .take(17)
        .position(|b| b == b';')
        .filter(|&pos| pos > 0)?;
    let (entity, end) = rest.split_at_checked(semi)?;
    let after = end.strip_prefix(';')?;

    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        let ch = char::from_u32(code)?;
        return Some((ch.to_string(), after));
    }

    let replacement = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "thinsp" => "\u{2009}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "euro" => "€",
        "pound" => "£",
        "yen" => "¥",
        "cent" => "¢",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "deg" => "°",
        "plusmn" => "±",
        "times" => "×",
        "divide" => "÷",
        "ndash" => "–",
        "mdash" => "—",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "hellip" => "…",
        "middot" => "·",
        "bull" => "•",
        "eacute" => "é",
        "egrave" => "è",
        "ecirc" => "ê",
        "euml" => "ë",
        "agrave" => "à",
        "aacute" => "á",
        "acirc" => "â",
        "auml" => "ä",
        "ccedil" => "ç",
        "icirc" => "î",
        "iuml" => "ï",
        "iacute" => "í",
        "igrave" => "ì",
        "ocirc" => "ô",
        "ouml" => "ö",
        "oacute" => "ó",
        "ograve" => "ò",
        "ugrave" => "ù",
        "ucirc" => "û",
        "uuml" => "ü",
        "uacute" => "ú",
        "yuml" => "ÿ",
        "oelig" => "œ",
        "aelig" => "æ",
        "Eacute" => "É",
        "Egrave" => "È",
        "Ecirc" => "Ê",
        "Euml" => "Ë",
        "Agrave" => "À",
        "Aacute" => "Á",
        "Acirc" => "Â",
        "Auml" => "Ä",
        "Ccedil" => "Ç",
        "Icirc" => "Î",
        "Iuml" => "Ï",
        "Ocirc" => "Ô",
        "Ouml" => "Ö",
        "Ugrave" => "Ù",
        "Ucirc" => "Û",
        "Uuml" => "Ü",
        "OElig" => "Œ",
        "AElig" => "Æ",
        _ => return None,
    };
    Some((replacement.to_owned(), after))
}

/// Drops HTML tags, decodes entities, and collapses all whitespace (including non-breaking spaces).
pub fn html_text(fragment: &str) -> String {
    static TAG_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("static regex"));
    let stripped = TAG_RE.replace_all(fragment, " ");
    let unescaped = unescape_html(&stripped);
    unescaped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Drops HTML tags AFTER decoding entities (matches Sofidy's `_text`).
pub fn unescape_then_strip_html_text(fragment: &str) -> String {
    static TAG_RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("static regex"));
    let unescaped = unescape_html(fragment);
    let stripped = TAG_RE.replace_all(&unescaped, " ");
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sanitize an outside-controlled string before logging: truncate and replace control chars with '?'.
pub fn safe_log(value: &str, limit: usize) -> String {
    let mut out = String::with_capacity(value.len().min(limit + 3));
    for (count, ch) in value.chars().enumerate() {
        if count >= limit {
            out.push_str("...");
            break;
        }
        let code = ch as u32;
        if code <= 0x1F || (0x7F..=0x9F).contains(&code) || code == 0x2028 || code == 0x2029 {
            out.push('?');
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn build_http_client(
    jar: Arc<MemoryCookieJar>,
    user_agent: &str,
    timeout: Duration,
    extra_headers: &[(&str, &str)],
) -> Result<reqwest::Client, NativeSidecarError> {
    let internal = || NativeSidecarError::new(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR");
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::USER_AGENT,
        HeaderValue::from_str(user_agent).map_err(|_| internal())?,
    );
    for (k, v) in extra_headers {
        headers.insert(
            http::header::HeaderName::from_bytes(k.as_bytes()).map_err(|_| internal())?,
            HeaderValue::from_str(v).map_err(|_| internal())?,
        );
    }
    crate::http::http_client_builder(Some(timeout))
        .cookie_provider(jar)
        .default_headers(headers)
        .build()
        .map_err(|_| internal())
}
