//! The request guards that need to know who calls and how far the setup is: the anonymous body
//! limit, CORS, the cross-site cookie guard and the setup gate.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::auth::cookies;
use crate::auth::settings::cors_origins;
use crate::error::raw;
use crate::http::client_ip::RequestOrigin;
use crate::http::{decoded_path, header_str, is_backend_path, is_same_origin};
use crate::setup_auth::{archive, setup};

const ANONYMOUS_BODY_PREFIXES: &[&str] = &["/api/setup", "/api/auth/", "/oauth2/register"];
const MAX_ANONYMOUS_BODY: u32 = 1024 * 1024;

/// Wraps `Limited` so `anonymous_body_limit` can tell when a streaming body tripped the 1 MiB
/// cap even if the inner extractor turned the body error into a 400.
struct TrackedLimited {
    inner: http_body_util::Limited<axum::body::Body>,
    exceeded: Arc<AtomicBool>,
}

impl http_body::Body for TrackedLimited {
    type Data = bytes::Bytes;
    type Error = axum::BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        let poll = Pin::new(&mut self.inner).poll_frame(cx);
        if let Poll::Ready(Some(Err(ref err))) = poll
            && err.is::<http_body_util::LengthLimitError>()
        {
            self.exceeded.store(true, Ordering::Release);
        }
        poll
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

fn payload_too_large(version: http::Version) -> Response {
    let mut response = raw::response(StatusCode::PAYLOAD_TOO_LARGE, raw::PAYLOAD_TOO_LARGE);
    if version < http::Version::HTTP_2 {
        response
            .headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    response
}

/// AnonymousBodyLimitFilter: refuses large or chunked bodies on the endpoints anyone can reach.
pub(super) async fn anonymous_body_limit(request: Request, next: Next) -> Response {
    let path = decoded_path(request.uri().path());
    if path != archive::IMPORT_PATH && ANONYMOUS_BODY_PREFIXES.iter().any(|p| path.starts_with(p)) {
        let version = request.version();
        let length = header_str(request.headers(), header::CONTENT_LENGTH)
            .and_then(|v| v.parse::<u64>().ok());
        if length.is_some_and(|l| l > u64::from(MAX_ANONYMOUS_BODY))
            || request.headers().contains_key(header::TRANSFER_ENCODING)
        {
            return payload_too_large(version);
        }
        let exceeded = Arc::new(AtomicBool::new(false));
        let (parts, body) = request.into_parts();
        let limited = axum::body::Body::new(TrackedLimited {
            inner: http_body_util::Limited::new(body, MAX_ANONYMOUS_BODY as usize),
            exceeded: Arc::clone(&exceeded),
        });
        let response = next.run(Request::from_parts(parts, limited)).await;
        if exceeded.load(Ordering::Acquire) {
            return payload_too_large(version);
        }
        return response;
    }
    next.run(request).await
}

fn origin_allowed(allowed: &[String], origin: &str) -> bool {
    let origin = origin.trim_end_matches('/');
    allowed
        .iter()
        .any(|a| a.trim_end_matches('/').eq_ignore_ascii_case(origin))
}

const CORS_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
const CORS_HEADERS: &[&str] = &["Content-Type", "Accept"];

fn invalid_cors() -> Response {
    (StatusCode::FORBIDDEN, "Invalid CORS request").into_response()
}

/// Spring's CorsFilter with the dynamic source: only /api/ routes have a policy.
pub(super) async fn cors(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !request.uri().path().starts_with("/api/") {
        return next.run(request).await;
    }
    let Some(allowed) = cors_origins(&state).await else {
        return next.run(request).await;
    };
    let vary = |response: &mut Response| {
        for v in [
            "Origin",
            "Access-Control-Request-Method",
            "Access-Control-Request-Headers",
        ] {
            response
                .headers_mut()
                .append(header::VARY, HeaderValue::from_static(v));
        }
    };
    let origin_header = header_str(request.headers(), header::ORIGIN).map(str::to_owned);
    let request_origin = request.extensions().get::<RequestOrigin>().cloned();
    let is_cors = match (&origin_header, &request_origin) {
        (Some(o), Some(r)) => !is_same_origin(r, o),
        (Some(_), None) => true,
        _ => false,
    };
    if !is_cors {
        let mut response = next.run(request).await;
        vary(&mut response);
        return response;
    }
    let origin = origin_header.unwrap_or_default();
    let preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if !origin_allowed(&allowed, &origin) {
        let mut response = invalid_cors();
        vary(&mut response);
        return response;
    }
    let origin_value = HeaderValue::from_str(&origin).unwrap_or(HeaderValue::from_static("null"));
    if preflight {
        let requested_method = header_str(request.headers(), header::ACCESS_CONTROL_REQUEST_METHOD)
            .unwrap_or_default();
        if !CORS_METHODS.contains(&requested_method) {
            return invalid_cors();
        }
        let requested_headers: Vec<String> =
            header_str(request.headers(), header::ACCESS_CONTROL_REQUEST_HEADERS)
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(str::to_owned)
                .collect();
        if requested_headers
            .iter()
            .any(|h| !CORS_HEADERS.iter().any(|a| a.eq_ignore_ascii_case(h)))
        {
            return invalid_cors();
        }
        let mut response = StatusCode::OK.into_response();
        vary(&mut response);
        let headers = response.headers_mut();
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_value);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET,POST,PUT,PATCH,DELETE,OPTIONS"),
        );
        if !requested_headers.is_empty()
            && let Ok(v) = HeaderValue::from_str(&requested_headers.join(", "))
        {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, v);
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("3600"),
        );
        return response;
    }
    let mut response = next.run(request).await;
    vary(&mut response);
    response
        .headers_mut()
        .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_value);
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    response
}

const CREDENTIAL_COOKIES: &[&str] = &[
    cookies::ACCESS,
    cookies::REFRESH,
    cookies::MFA_CHALLENGE,
    cookies::PERSISTENT,
];

/// CrossSiteCookieRequestMatcher: a state-changing, cookie-authenticated request from another
/// origin is refused, unless that origin is on the CORS allow-list.
pub(super) async fn cross_site_guard(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let state_changing = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    let path = decoded_path(request.uri().path());
    let has_credential_cookie = CREDENTIAL_COOKIES
        .iter()
        .any(|c| cookies::read(request.headers(), c).is_some());
    if !state_changing || !has_credential_cookie {
        return next.run(request).await;
    }
    let sec_fetch_site = header_str(
        request.headers(),
        header::HeaderName::from_static("sec-fetch-site"),
    );
    let sec_fetch_cross =
        sec_fetch_site.is_some_and(|site| site != "same-origin" && site != "none");
    let origin_cross = {
        let source = header_str(request.headers(), header::ORIGIN)
            .or_else(|| header_str(request.headers(), header::REFERER));
        let origin = request.extensions().get::<RequestOrigin>();
        match (source, origin) {
            (Some(s), Some(o)) => !is_same_origin(o, s),
            (Some(_), None) => true,
            (None, _) => false,
        }
    };
    let cross = if sec_fetch_site.is_some() {
        sec_fetch_cross
    } else {
        origin_cross
    };
    if cross {
        let allow_listed = match header_str(request.headers(), header::ORIGIN) {
            // /oauth2 as well: a frontend served from an allow-listed origin posts the consent
            // form there.
            Some(origin) if path.starts_with("/api/") || path.starts_with("/oauth2/") => {
                cors_origins(&state)
                    .await
                    .is_some_and(|list| origin_allowed(&list, origin))
            }
            _ => false,
        };
        if !allow_listed {
            return raw::response(StatusCode::FORBIDDEN, raw::CROSS_SITE);
        }
    }
    next.run(request).await
}

/// The authorization server's filter chain answers before the API chain's SetupFilter.
const SECURITY_CHAIN_ENDPOINTS: &[&str] = &[
    "/oauth2/authorize",
    "/oauth2/token",
    "/oauth2/revoke",
    "/oauth2/introspect",
    "/oauth2/device_authorization",
    "/oauth2/jwks",
    "/.well-known/oauth-authorization-server",
];

fn allowed_during_setup(path: &str) -> bool {
    path.starts_with("/api/setup/")
        || path == "/api/setup"
        || SECURITY_CHAIN_ENDPOINTS.contains(&path)
        || matches!(
            path,
            "/actuator/health"
                | "/actuator/health/liveness"
                | "/actuator/health/readiness"
                | "/actuator/info"
        )
}

/// SetupFilter: everything but the wizard, the probes and the SPA waits for setup.
pub(super) async fn setup_gate(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let complete = setup::is_complete_cached(&state).await;
    if matches!(complete, Ok(true)) {
        return next.run(request).await;
    }
    let path = decoded_path(request.uri().path());
    if allowed_during_setup(&path) || !is_backend_path(&path) {
        return next.run(request).await;
    }
    if let Err(e) = complete {
        return e.into_response();
    }
    let mut response = raw::response(StatusCode::SERVICE_UNAVAILABLE, raw::SETUP_REQUIRED);
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}
