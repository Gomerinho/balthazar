//! Dev-only HTTP fault injector driven by the `X-Dev-Fault` request header.
//!
//! Installed by `routes::build` only when `state.config.is_dev` (`PICSOU_PROFILE=dev`).
//! Outside dev, this middleware is never attached and `X-Dev-Fault` is completely ignored.

use std::time::Duration;

use axum::extract::Request;
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::http::decoded_path;

pub const HEADER_NAME: &str = "x-dev-fault";
const MAX_SLOW_MS: u64 = 10_000;

tokio::task_local! {
    static PRICE_UNAVAILABLE: bool;
}

/// True while the current dev request carries `X-Dev-Fault: price-unavailable`.
pub fn price_unavailable() -> bool {
    PRICE_UNAVAILABLE
        .try_with(|active| *active)
        .unwrap_or(false)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Faults {
    db_busy: bool,
    price_unavailable: bool,
    delay_ms: u64,
}

impl Faults {
    fn is_empty(self) -> bool {
        !self.db_busy && !self.price_unavailable && self.delay_ms == 0
    }
}

fn parse_header(headers: &HeaderMap) -> Faults {
    let mut faults = Faults::default();
    for raw_value in headers.get_all(HEADER_NAME) {
        let Ok(value) = raw_value.to_str() else {
            tracing::debug!("Ignoring non-UTF-8 {HEADER_NAME} header value");
            continue;
        };
        for entry in value.split(',') {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            match lower.as_str() {
                "db-busy" => faults.db_busy = true,
                "price-unavailable" => faults.price_unavailable = true,
                other => {
                    if let Some(ms_str) = other
                        .strip_prefix("slow-")
                        .and_then(|rest| rest.strip_suffix("ms"))
                        && let Ok(ms) = ms_str.parse::<u64>()
                        && ms > 0
                    {
                        faults.delay_ms = faults
                            .delay_ms
                            .saturating_add(ms.min(MAX_SLOW_MS))
                            .min(MAX_SLOW_MS);
                    } else {
                        tracing::debug!("Ignoring unknown {HEADER_NAME} fault: {lower}");
                    }
                }
            }
        }
    }
    faults
}

/// Injects dev-only faults requested via `X-Dev-Fault`.
///
/// Must only be attached to the router when `Config::is_dev` is `true`.
pub async fn inject(request: Request, next: Next) -> Response {
    let faults = parse_header(request.headers());
    if faults.is_empty() {
        return next.run(request).await;
    }

    if faults.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(faults.delay_ms)).await;
    }

    if faults.db_busy {
        let path = decoded_path(request.uri().path());
        if path == "/api" || path.starts_with("/api/") {
            return AppError::from(crate::db::Error::Busy).into_response();
        }
    }

    if faults.price_unavailable {
        PRICE_UNAVAILABLE
            .scope(true, async move { next.run(request).await })
            .await
    } else {
        next.run(request).await
    }
}
