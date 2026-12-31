//! Access keys, the member profile and the OAuth2 authorization server.

pub mod access_keys;
pub mod common;
pub mod oauth;
pub mod profile;
pub mod scopes;

use http::Method;

use crate::AppState;
use crate::http::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .permit_all(Some(Method::GET), "/.well-known/oauth-protected-resource")
        .permit_all(Some(Method::GET), "/.well-known/oauth-authorization-server")
        .permit_all(Some(Method::POST), "/oauth2/register")
        .permit_all(None, "/oauth2/authorize")
        .permit_all(Some(Method::POST), "/oauth2/token")
        .permit_all(Some(Method::POST), "/oauth2/revoke")
        .permit_all(Some(Method::POST), "/oauth2/introspect")
        .permit_all(Some(Method::POST), "/oauth2/device_authorization")
        .permit_all(Some(Method::GET), "/oauth2/device_verification")
        .permit_all(Some(Method::GET), "/oauth2/jwks");

    routes
        .get("/api/access-keys", access_keys::list)
        .post("/api/access-keys", access_keys::create)
        .delete("/api/access-keys/{id}", access_keys::delete);

    routes
        .get("/api/me/profile", profile::get)
        .put("/api/me/profile", profile::replace);

    routes
        .get("/api/connected-apps", oauth::apps::list)
        .delete("/api/connected-apps/{id}", oauth::apps::revoke)
        // allowed(route-without-auth): the layer wants a session; an OAuth client is no member's row
        .get("/api/oauth2/consent-info", oauth::clients::consent_info)
        .post("/oauth2/register", oauth::clients::register)
        .get(
            "/.well-known/oauth-protected-resource",
            oauth::server::protected_resource_metadata,
        );

    routes
        .get(
            "/.well-known/oauth-authorization-server",
            oauth::server::authorization_server_metadata,
        )
        .get("/oauth2/authorize", oauth::server::authorize)
        .post("/oauth2/authorize", oauth::server::authorize)
        .post("/oauth2/token", oauth::server::token)
        .post("/oauth2/revoke", oauth::server::client_authenticated)
        .post("/oauth2/introspect", oauth::server::client_authenticated)
        .post(
            "/oauth2/device_authorization",
            oauth::server::client_authenticated,
        )
        .get(
            "/oauth2/device_verification",
            oauth::server::device_verification,
        )
        .get("/oauth2/jwks", oauth::server::jwks);
}

/// Startup work of the identity module: the first-party OAuth client (seedIosClientRunner).
pub async fn on_startup(state: &AppState) -> anyhow::Result<()> {
    oauth::clients::seed_ios_client(state).await?;
    Ok(())
}
