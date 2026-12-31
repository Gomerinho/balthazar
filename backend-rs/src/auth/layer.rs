//! The security chain after CSRF and the setup gate: authenticate the request (access JWT,
//! remember-me token, access key or MCP token), then authorize it against
//! the anonymous routes modules declare, the admin role and the authenticated default.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use crate::AppState;
use crate::auth::cookies::{self, Cookies};
use crate::auth::jwt::TokenType;
use crate::auth::{
    AuthMethod, MCP_AUDIENCE, Principal, Role, access_key, persistent, settings, users,
};
use crate::db;
use crate::error::{AppError, Problem, raw};
use crate::http::client_ip::RequestOrigin;
use crate::http::rate_limit::policies;
use crate::http::routes::{PermitRule, pattern_matches};
use crate::http::{decoded_path, is_backend_path};

#[derive(Clone)]
pub struct SecurityState {
    pub app: AppState,
    pub permits: Arc<[PermitRule]>,
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ").map(|t| t.trim().to_owned())
}

/// Whether an `oauth2_authorization` metadata column marks its token as revoked.
pub fn token_metadata_invalidated(raw: Option<&str>) -> bool {
    raw.and_then(|r| serde_json::from_str::<Value>(r).ok())
        .and_then(|v| v.get("metadata.token.invalidated").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Verifies that an OAuth2-issued JWT (`type=mcp`, or `type=access` minted by the authorization
/// server) still has a live, non-invalidated row in `oauth2_authorization`. Ensures both
/// connected-app revocation (`DELETE /api/connected-apps/{id}`) and authorization-code replay
/// invalidation (`metadata.token.invalidated = true`) take effect immediately.
async fn oauth_access_token_active(
    state: &AppState,
    principal_name: &str,
    token: &str,
) -> db::Result<bool> {
    let row: Option<Option<String>> = db::query_scalar(db::sql!(
        "SELECT access_token_metadata FROM oauth2_authorization \
         WHERE access_token_value = ?1 AND principal_name = ?2 \
         LIMIT 1"
    ))
    .bind(token)
    .bind(principal_name)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.is_some_and(|metadata| !token_metadata_invalidated(metadata.as_deref())))
}

/// JwtTokenAuthenticator.authenticate: an access JWT of an activated user whose token version
/// still matches.
pub async fn authenticate_access_token(
    state: &AppState,
    token: &str,
) -> db::Result<Option<Principal>> {
    if token.trim().is_empty() {
        return Ok(None);
    }
    let Ok(claims) = state.jwt.parse(token) else {
        return Ok(None);
    };
    if !claims.is(TokenType::Access) {
        return Ok(None);
    }
    let Some(uid) = claims.uid else {
        return Ok(None);
    };
    let Some(user) = users::find_by_id(&state.db, uid).await? else {
        return Ok(None);
    };
    if !user.activated || claims.tv != Some(user.token_version) {
        return Ok(None);
    }
    if claims.is_authorization_server_token()
        && !oauth_access_token_active(state, &user.username, token).await?
    {
        return Ok(None);
    }
    Ok(Some(Principal::session(user)))
}

/// JwtTokenAuthenticator.authenticateMcpToken: a type=mcp token for the picsou-mcp audience.
async fn authenticate_mcp_token(state: &AppState, token: &str) -> db::Result<Option<Principal>> {
    let Ok(claims) = state.jwt.parse(token) else {
        return Ok(None);
    };
    if claims.kind.as_deref() != Some("mcp") || !claims.audience_contains(MCP_AUDIENCE) {
        return Ok(None);
    }
    let Some(uid) = claims.uid else {
        return Ok(None);
    };
    let Some(user) = users::find_by_id(&state.db, uid).await? else {
        return Ok(None);
    };
    if !user.activated || claims.tv != Some(user.token_version) {
        return Ok(None);
    }
    if !oauth_access_token_active(state, &user.username, token).await? {
        return Ok(None);
    }
    let scopes = claims
        .scope
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Ok(Some(Principal {
        user,
        method: AuthMethod::OAuthToken { scopes },
    }))
}

/// PersistentTokenAuthFilter: restores a session from a remember-me cookie, rotating it.
async fn restore_from_persistent(
    state: &AppState,
    headers: &HeaderMap,
    cookies: &mut Cookies,
) -> db::Result<Option<Principal>> {
    let Some(cookie) = cookies::read(headers, cookies::PERSISTENT).filter(|c| !c.trim().is_empty())
    else {
        return Ok(None);
    };
    let Some(issued) = persistent::validate_and_rotate(state, &cookie).await? else {
        cookies.clear_persistent();
        return Ok(None);
    };
    let session = &issued.session;
    let user = users::find_by_id(&state.db, session.user_id).await?;
    let Some(user) = user.filter(|user| user.activated) else {
        cookies.clear_persistent();
        return Ok(None);
    };
    if !session.trusted_for_2fa && users::mfa_enabled(&state.db, user.id).await? {
        cookies.clear_persistent();
        return Ok(None);
    }
    cookies.access_and_refresh(
        &state.jwt,
        &state.jwt.access_token(&user),
        &state.jwt.refresh_token(&user, Some(session.series_id)),
        true,
    );
    let remaining = (session.expires_at - state.clock.now())
        .num_seconds()
        .max(0);
    cookies.persistent(&issued.cookie_value, u64::try_from(remaining).unwrap_or(0));
    Ok(Some(Principal::session(user)))
}

enum Outcome {
    Continue(Option<Principal>),
    Respond(Response),
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "session"))]
async fn authenticate(
    state: &AppState,
    path: &str,
    headers: &HeaderMap,
    cookies: &mut Cookies,
) -> db::Result<Outcome> {
    if pattern_matches("/mcp/**", path) {
        let mut principal = None;
        if let Some(token) = bearer(headers).filter(|t| !t.is_empty()) {
            if token.starts_with(access_key::PREFIX) {
                if let Some(key) = access_key::validate(state, &token).await? {
                    if !state
                        .limits
                        .try_consume(&policies::MCP_KEY, &key.key_id.to_string())
                    {
                        return Ok(Outcome::Respond(raw::response(
                            StatusCode::TOO_MANY_REQUESTS,
                            raw::ACCESS_KEY_RATE_LIMITED,
                        )));
                    }
                    principal = Some(Principal {
                        user: key.owner,
                        method: AuthMethod::AccessKey {
                            key_id: key.key_id,
                            scopes: key.scopes,
                        },
                    });
                }
            } else if let Some(mcp) = authenticate_mcp_token(state, &token).await? {
                if !state
                    .limits
                    .try_consume(&policies::MCP_KEY, &format!("oauth:{}", mcp.user.id))
                {
                    return Ok(Outcome::Respond(raw::response(
                        StatusCode::TOO_MANY_REQUESTS,
                        raw::ACCESS_KEY_RATE_LIMITED,
                    )));
                }
                principal = Some(mcp);
            }
        }
        return Ok(Outcome::Continue(principal));
    }
    let mut principal = None;
    if is_backend_path(path) {
        let token = cookies::read(headers, cookies::ACCESS).or_else(|| {
            bearer(headers).filter(|t| !t.is_empty() && !t.starts_with(access_key::PREFIX))
        });
        if let Some(token) = token {
            principal = authenticate_access_token(state, &token).await?;
        }
        if principal.is_none() {
            principal = restore_from_persistent(state, headers, cookies).await?;
        }
    }
    Ok(Outcome::Continue(principal))
}

fn mcp_challenge(origin: &RequestOrigin) -> Response {
    let mut response = StatusCode::UNAUTHORIZED.into_response();
    let value = format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
        origin.base_url()
    );
    if let Ok(value) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

/// Middleware: authentication then authorization.
pub async fn secure(
    State(security): State<SecurityState>,
    mut request: Request,
    next: Next,
) -> Response {
    let state = &security.app;
    let secure_cookies = settings::secure_cookies(state).await;
    let mut cookies = Cookies::new(secure_cookies);
    let path = decoded_path(request.uri().path());
    let principal = match authenticate(state, &path, request.headers(), &mut cookies).await {
        Ok(Outcome::Continue(p)) => p,
        Ok(Outcome::Respond(response)) => return with_cookies(response, &cookies),
        // Whether the session is good is unknown: a 401 would sign the member out.
        Err(e) => return AppError::from(e).into_response(),
    };
    if let Some(p) = &principal {
        tracing::Span::current().record("member_id", p.user.member_id);
    }
    let method = request.method().clone();
    let spa_read = (method == Method::GET || method == Method::HEAD) && !is_backend_path(&path);
    let permitted = spa_read
        || security
            .permits
            .iter()
            .any(|rule| rule.matches(&method, &path));
    let response = if permitted {
        if let Some(p) = principal {
            request.extensions_mut().insert(p);
        }
        next.run(request).await
    } else if pattern_matches("/api/admin/**", &path) {
        match principal {
            Some(p) if p.role() == Some(Role::Admin) => {
                request.extensions_mut().insert(p);
                next.run(request).await
            }
            Some(_) => Problem::with_detail(StatusCode::FORBIDDEN, "Access Denied").into_response(),
            None => raw::response(StatusCode::UNAUTHORIZED, raw::UNAUTHORIZED),
        }
    } else {
        match principal {
            Some(p) => {
                request.extensions_mut().insert(p);
                next.run(request).await
            }
            None if pattern_matches("/mcp/**", &path) => {
                let origin = request.extensions().get::<RequestOrigin>().cloned();
                mcp_challenge(&origin.unwrap_or(RequestOrigin {
                    scheme: "http",
                    host: "localhost".into(),
                    port: 80,
                }))
            }
            None => raw::response(StatusCode::UNAUTHORIZED, raw::UNAUTHORIZED),
        }
    };
    with_cookies(response, &cookies)
}

/// The filter's Set-Cookie headers go before the handler's, as the Java filter writes first.
fn with_cookies(mut response: Response, cookies: &Cookies) -> Response {
    if cookies.is_empty() {
        return response;
    }
    let handler_cookies: Vec<HeaderValue> = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    response.headers_mut().remove(header::SET_COOKIE);
    let filter_cookies = cookies
        .headers()
        .iter()
        .filter_map(|h| HeaderValue::from_str(h).ok());
    for value in filter_cookies.chain(handler_cookies) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}
