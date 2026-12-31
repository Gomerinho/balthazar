//! The assembly of the HTTP surface: every module registers its routes here, so the full (method,
//! path) list is known, and the router gets its security layers, in their order.

mod guards;

use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use tower_http::compression::predicate::{Predicate, SizeAbove};
use tower_http::compression::{CompressionLayer, CompressionLevel};

use crate::AppState;
use crate::auth::layer::{self, SecurityState};
use crate::http::routes::Routes;
use crate::http::{self, client_ip};

/// Every module's routes. A module adds its routes in its own register function.
pub fn all() -> Routes {
    let mut routes = Routes::default();
    crate::actuator::register(&mut routes);
    crate::setup_auth::register(&mut routes);
    crate::identity::register(&mut routes);
    crate::admin::register(&mut routes);
    crate::accounts::register(&mut routes);
    crate::budget::register(&mut routes);
    crate::wealth::register(&mut routes);
    crate::market::register(&mut routes);
    crate::sync::register(&mut routes);
    crate::connectors::register(&mut routes);
    crate::transfer::register(&mut routes);
    crate::jobs::register(&mut routes);
    crate::mcp::register(&mut routes);
    crate::ai::register(&mut routes);
    routes
}

/// Axum applies the last layer first on the way in.
pub fn build(routes: Routes, state: AppState) -> Router {
    let (router, permits) = routes.into_parts();
    let security = SecurityState {
        app: state.clone(),
        permits: permits.into(),
    };
    let mut router = router
        .method_not_allowed_fallback(http::method_not_allowed)
        .fallback(http::fallback)
        .layer(from_fn(http::finish_login_completions))
        .layer(from_fn_with_state(state.clone(), http::mark_price_refresh));
    if state.config.is_dev {
        router = router.layer(from_fn(http::dev_fault::inject));
    }
    router
        .layer(from_fn_with_state(security, layer::secure))
        .layer(from_fn_with_state(state.clone(), guards::setup_gate))
        .layer(from_fn_with_state(state.clone(), guards::cross_site_guard))
        .layer(from_fn(http::catch_panics))
        .layer(from_fn_with_state(state.clone(), guards::cors))
        .layer(from_fn(guards::anonymous_body_limit))
        // Wrap every early return, but resolve the public scheme first for HSTS.
        .layer(from_fn_with_state(state.clone(), http::security_headers))
        .layer(from_fn_with_state(state.clone(), client_ip::resolve))
        .layer(from_fn(http::render_problems))
        // Brotli's Default quality in async-compression is 11 (archival), which adds tens of
        // milliseconds of CPU per response; Precise(4) keeps high compression at dynamic speed.
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Precise(4))
                .compress_when(SizeAbove::new(20).and(http::CompressibleType)),
        )
        .layer(from_fn(http::trace::trace))
        .with_state(state)
}
