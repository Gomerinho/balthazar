//! One span and one line per request. tower-http's TraceLayer is not used: its answer hook does not
//! see the route, and it logs nothing for a client that leaves before the answer.

use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use tracing::{Instrument, Span, field};
use uuid::Uuid;

/// Finds the lines of a request in the log. Always ours: one the client sends is ignored.
const REQUEST_ID: &str = "x-request-id";

/// Logs the end of the request when dropped, which a client that leaves also causes.
struct InFlight {
    span: Span,
    started: Instant,
    status: Option<StatusCode>,
    /// A health check or a file of the frontend: only a failure is worth a line.
    quiet: bool,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let failed = self
            .status
            .is_some_and(|s| s.is_client_error() || s.is_server_error());
        if self.quiet && !failed {
            return;
        }
        let duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let _in_request = self.span.enter();
        match self.status {
            Some(status) => {
                tracing::info!(status = status.as_u16(), duration_ms, "request answered");
            }
            None => tracing::info!(duration_ms, "request dropped before its answer"),
        }
    }
}

/// The span holds the pattern of the route, never the path or the query: they can hold a code or a
/// token. The line comes when the answer starts: the body of an event stream is still to be sent.
pub async fn trace(request: Request, next: Next) -> Response {
    let route = request.extensions().get::<MatchedPath>().cloned();
    let route = route.as_ref().map(MatchedPath::as_str);
    let id = Uuid::new_v4().to_string();
    // At the level of an error, for RUST_LOG=warn to keep the id on the lines it lets through.
    let span = tracing::error_span!(
        "request",
        id,
        method = request.method().as_str(),
        route = route.unwrap_or("none"),
        member_id = field::Empty
    );
    let mut in_flight = InFlight {
        span: span.clone(),
        started: Instant::now(),
        status: None,
        quiet: route.is_none_or(|r| r.starts_with("/actuator/health")),
    };
    let mut response = next.run(request).instrument(span).await;
    in_flight.status = Some(response.status());
    if let Ok(id) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(REQUEST_ID, id);
    }
    response
}
