//! The HTTP pieces that know nothing of who calls: the route registry type, JSON, the client
//! address, rate limits, response headers, compression and the SPA fallback.

pub mod body;
pub mod client_ip;
pub mod json;
pub mod params;
pub mod rate_limit;
pub mod replay;
pub mod routes;
pub mod spa;

use std::cell::Cell;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tower_http::compression::predicate::Predicate;

use crate::AppState;
use crate::error::{PendingProblem, Problem};
use client_ip::RequestOrigin;
use futures::FutureExt;
use reqwest::redirect::Policy;

/// What reqwest follows by default.
const MAX_REDIRECTS: usize = 10;
const BACKEND_PREFIXES: &[&str] = &[
    "/api",
    "/oauth2",
    "/.well-known/oauth-",
    "/actuator",
    "/mcp",
];
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self'; connect-src 'self'; frame-ancestors 'none'";
const COMPRESSIBLE: &[&str] = &[
    "text/html",
    "text/plain",
    "text/css",
    "text/javascript",
    "application/javascript",
    "application/json",
    "application/manifest+json",
    "image/svg+xml",
];

pub const APP_USER_AGENT: &str = concat!("picsou/", env!("CARGO_PKG_VERSION"));
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// What every outbound client starts from. It follows no redirect, which could hand a login to
/// another host. `total` bounds a whole request, its body included; `None` is for a client whose
/// requests each set their own, or stay open (a WebSocket).
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that starts a client, for the timeout and the redirects to be chosen"
)]
pub fn http_client_builder(total: Option<Duration>) -> reqwest::ClientBuilder {
    let mut builder = reqwest::Client::builder().redirect(Policy::none());
    if let Some(proxy) = replay::client_proxy() {
        builder = builder.proxy(proxy);
    }
    match total {
        Some(total) => builder.timeout(total),
        None => builder,
    }
}

/// Follows a redirect within the scheme, host and port first asked, and fails on any other: a 307
/// sends the body again, a password included.
pub fn same_origin_redirects() -> Policy {
    Policy::custom(|attempt| {
        let same = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if !same {
            attempt.error("redirected to another host")
        } else if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

/// SpaPaths.isBackend: the URL space the SPA never answers.
pub fn is_backend_path(path: &str) -> bool {
    BACKEND_PREFIXES.iter().any(|p| path.starts_with(p))
}

/// The percent-decoded path routing decisions use (/%61pi is /api).
pub fn decoded_path(raw: &str) -> String {
    percent_encoding::percent_decode_str(raw)
        .decode_utf8_lossy()
        .into_owned()
}

pub fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Same scheme, host and port as the request (CorsUtils / CrossSiteCookieRequestMatcher).
pub(crate) fn is_same_origin(origin: &RequestOrigin, url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let default = |scheme: &str| {
        if scheme.eq_ignore_ascii_case("https") {
            443
        } else {
            80
        }
    };
    parsed.scheme().eq_ignore_ascii_case(origin.scheme)
        // `Url::host_str` keeps the brackets of an IPv6 host, as `RequestOrigin::host` does: compare without.
        && host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .eq_ignore_ascii_case(origin.host.trim_start_matches('[').trim_end_matches(']'))
        && parsed.port().unwrap_or_else(|| default(parsed.scheme())) == origin.port
}

/// Apply the response policy without replacing route-specific caching or a stricter CSP.
pub async fn security_headers(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let backend = is_backend_path(&decoded_path(request.uri().path()));
    let secure = request
        .extensions()
        .get::<RequestOrigin>()
        .is_some_and(RequestOrigin::is_secure);
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if backend && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, no-store, max-age=0, must-revalidate"),
        );
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        headers.insert(header::EXPIRES, HeaderValue::from_static("0"));
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_XSS_PROTECTION, HeaderValue::from_static("0"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // Served logos have their own policy.
    if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
    }
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    if state.config.hsts_enabled && secure {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000 ; includeSubDomains"),
        );
    }
    response
}

/// What a screen's answer holds, each case saying more than the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Answer {
    Live,
    /// A price from before: the screen says so.
    Earlier,
    /// A price a background fetch is about to replace: the screen is worth reading again.
    Refreshing,
}

tokio::task_local! {
    /// Set while a screen's request is answered.
    static ANSWER: Cell<Answer>;
}

/// Whether a screen waits for this answer: it can then be given an earlier price, and be told so.
pub fn in_screen_request() -> bool {
    ANSWER.try_with(|_| ()).is_ok()
}

pub fn mark_answer(holds: Answer) {
    let _ = ANSWER.try_with(|answer| answer.set(answer.get().max(holds)));
}

/// Answers a GET under /api as a screen's: known prices at once, the live ones fetched behind. An
/// answer holding an earlier price says so. One being fetched also carries the count of fetches
/// that had brought a value when the request came in, so the SPA reads it again once that count
/// has moved.
pub async fn mark_price_refresh(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if request.method() != Method::GET || !request.uri().path().starts_with("/api/") {
        return next.run(request).await;
    }
    let (_, landed) = state.market.prices().refresh_progress();
    let (mut response, holds) = ANSWER
        .scope(Cell::new(Answer::Live), async {
            let response = next.run(request).await;
            (response, ANSWER.with(Cell::get))
        })
        .await;
    let headers = response.headers_mut();
    if holds >= Answer::Earlier {
        headers.insert("x-prices-earlier", HeaderValue::from_static("1"));
    }
    if holds == Answer::Refreshing {
        headers.insert("x-prices-refreshing", HeaderValue::from(landed));
    }
    response
}

/// Writes the body of every pending ProblemDetail with the request path as instance.
pub async fn render_problems(request: Request, next: Next) -> Response {
    let instance = request.uri().path().to_owned();
    let mut response = next.run(request).await;
    if let Some(PendingProblem(problem)) = response.extensions_mut().remove::<PendingProblem>() {
        let (parts, _) = response.into_parts();
        return Response::from_parts(parts, axum::body::Body::from(problem.render(&instance)));
    }
    response
}

/// A handler that panics answers 500, as an uncaught exception did in the Java backend. Left to
/// unwind, it closes the connection without a response and the SPA reports the server as
/// unreachable.
pub async fn catch_panics(request: Request, next: Next) -> Response {
    let route = format!("{} {}", request.method(), request.uri().path());
    match AssertUnwindSafe(next.run(request)).catch_unwind().await {
        Ok(response) => response,
        Err(panic) => {
            let reason = panic
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "no message".to_owned());
            crate::error::AppError::Internal(format!("panic in {route}: {reason}")).into_response()
        }
    }
}

/// A bank login's completion runs to its end even when the browser leaves (#350). Approving in
/// the bank's app sends a phone's browser to the background, and the OS drops the request still
/// waiting on `/auth/complete`; axum then drops the handler with it, and the session the bank just
/// granted was never stored, so the panel's status polling waited for nothing. The handler runs as
/// its own task, so only the answer is lost; each connector's own timeouts still bound it, and a
/// panic is handed back to `catch_panics`. Enable Banking's completion is
/// `/api/sync/complete` (#920): a bank with several accounts (N26 and its Spaces) outlasts the
/// phone's browser, and the requisition stayed pending with nothing imported.
pub async fn finish_login_completions(request: Request, next: Next) -> Response {
    if request.method() != Method::POST || !is_login_completion(request.uri().path()) {
        return next.run(request).await;
    }
    tokio::spawn(next.run(request))
        .await
        .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
}

fn is_login_completion(path: &str) -> bool {
    path.ends_with("/auth/complete") || path == "/api/sync/complete"
}

/// No route: the SPA for a browser read outside the backend, else Spring's 404.
pub async fn fallback(State(state): State<AppState>, request: Request) -> Response {
    let path = decoded_path(request.uri().path());
    let read = request.method() == Method::GET || request.method() == Method::HEAD;
    if read
        && !is_backend_path(&path)
        && let Some(location) = &state.config.spa_location
        && let Some(response) = spa::serve(location, &path, request.headers()).await
    {
        return response;
    }
    not_found(&path)
}

pub fn not_found(path: &str) -> Response {
    Problem::with_detail(
        StatusCode::NOT_FOUND,
        format!("No static resource {}.", path.trim_start_matches('/')),
    )
    .into_response()
}

pub async fn method_not_allowed(request: Request) -> Response {
    Problem::with_detail(
        StatusCode::METHOD_NOT_ALLOWED,
        format!("Method '{}' is not supported.", request.method()),
    )
    .into_response()
}

#[derive(Clone, Copy)]
pub struct CompressibleType;

impl Predicate for CompressibleType {
    fn should_compress<B: http_body::Body>(&self, response: &http::Response<B>) -> bool {
        let content_type = header_str(response.headers(), header::CONTENT_TYPE).unwrap_or_default();
        let essence = content_type.split(';').next().unwrap_or_default().trim();
        COMPRESSIBLE.contains(&essence)
    }
}
