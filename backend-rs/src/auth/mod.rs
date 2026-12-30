//! Authentication: JWT session cookies, remember-me tokens, access keys, and the Auth extractor
//! handlers use to get the signed-in user, the effective member and how they authenticated.

pub mod access_key;
pub mod cookies;
pub mod jwt;
pub mod layer;
pub mod password;
pub mod persistent;
pub mod settings;
pub mod users;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use http::StatusCode;

use crate::error::{AppError, raw};
pub use users::{AppUser, Role};

/// The audience of the MCP tokens minted by the OAuth2 authorization server.
pub const MCP_AUDIENCE: &str = "picsou-mcp";

/// How the request authenticated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMethod {
    /// A web or native-app session: access JWT (cookie or Bearer) or a remember-me token.
    Session,
    /// A personal access key (psk_), limited to its scopes, limited to its owner.
    AccessKey { key_id: i64, scopes: Vec<String> },
    /// An OAuth2 token for the MCP surface, limited to its scopes.
    OAuthToken { scopes: Vec<String> },
}

/// The authenticated principal the authentication layer stores in the request extensions.
#[derive(Debug, Clone)]
pub struct Principal {
    pub user: AppUser,
    pub method: AuthMethod,
}

impl Principal {
    pub fn session(user: AppUser) -> Self {
        Self {
            user,
            method: AuthMethod::Session,
        }
    }

    /// The Spring role authority; scoped credentials carry scopes only, never a role.
    pub fn role(&self) -> Option<Role> {
        matches!(self.method, AuthMethod::Session).then_some(self.user.role)
    }
}

/// The signed-in user for a handler. Rejects with the 401 problem when there is none.
#[derive(Debug, Clone)]
pub struct Auth {
    pub user: AppUser,
    pub method: AuthMethod,
    /// The member whose data the request reads and writes: always the signed-in user's own.
    pub member_id: i64,
}

impl Auth {
    pub fn has_scope(&self, scope: &str) -> bool {
        match &self.method {
            AuthMethod::Session => false,
            AuthMethod::AccessKey { scopes, .. } | AuthMethod::OAuthToken { scopes } => {
                scopes.iter().any(|s| s == scope)
            }
        }
    }
}

pub struct Unauthenticated;

impl IntoResponse for Unauthenticated {
    fn into_response(self) -> Response {
        raw::response(StatusCode::UNAUTHORIZED, raw::UNAUTHORIZED)
    }
}

impl Auth {
    fn of(principal: Principal) -> Self {
        Self {
            member_id: principal.user.member_id,
            user: principal.user,
            method: principal.method,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Auth {
    type Rejection = Unauthenticated;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Principal>()
            .cloned()
            .map(Self::of)
            .ok_or(Unauthenticated)
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for Auth {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Option<Self>, Self::Rejection> {
        Ok(parts.extensions.get::<Principal>().cloned().map(Self::of))
    }
}
