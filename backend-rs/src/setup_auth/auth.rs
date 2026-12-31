//! AuthController and SessionIssuer: password login with the MFA gate, MFA challenge, token
//! refresh, logout, username and password changes, the password reset of the administrator recovery.

use std::sync::LazyLock;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::AppState;
use crate::auth::cookies::{self, Cookies};
use crate::auth::jwt::TokenType;
use crate::auth::settings;
use crate::auth::{AppUser, Auth, Role, password, persistent, users};
use crate::error::{AppError, AppResult, Problem};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Path, Validate, null_as_false};
use crate::http::rate_limit::policies;
use crate::setup_auth::audit::{self, AuditContext};
use crate::setup_auth::mfa;

static USERNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9._-]+$").expect("static regex"));

/// The body every successful sign-in returns, in the Java HashMap's order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UserPayload {
    role: &'static str,
    display_name: String,
    username: String,
    member_id: i64,
}

pub(crate) fn user_payload(user: &AppUser) -> axum::Json<UserPayload> {
    axum::Json(UserPayload {
        role: user.role.as_str(),
        display_name: user.display_name.clone(),
        username: user.username.clone(),
        member_id: user.member_id,
    })
}

pub(crate) async fn cookie_jar(state: &AppState) -> Cookies {
    Cookies::new(settings::secure_cookies(state).await)
}

fn persistent_cookie(headers: &HeaderMap) -> Option<String> {
    cookies::read(headers, cookies::PERSISTENT).filter(|c| !c.trim().is_empty())
}

fn current_series(headers: &HeaderMap) -> Option<Uuid> {
    persistent_cookie(headers).and_then(|c| persistent::series_from_cookie(&c))
}

async fn verified_series_for(
    state: &AppState,
    headers: &HeaderMap,
    user: &AppUser,
) -> AppResult<Option<Uuid>> {
    match persistent_cookie(headers) {
        Some(cookie) => Ok(persistent::find_verified_active(state, &cookie)
            .await?
            .filter(|s| s.user_id == user.id)
            .map(|s| s.series_id)),
        None => Ok(None),
    }
}

/// Fresh access and refresh cookies for a browser already signed in, still bound to its
/// remember-me series when it has one.
fn renew_session(
    state: &AppState,
    jar: &mut Cookies,
    user: &AppUser,
    persistent_device: bool,
    series: Option<Uuid>,
) {
    let series = series.filter(|_| persistent_device);
    jar.access_and_refresh(
        &state.jwt,
        &state.jwt.access_token(user),
        &state.jwt.refresh_token(user, series),
        persistent_device,
    );
}

/// The client address and headers of the request a session is issued for.
#[derive(Clone, Copy)]
pub struct RequestInfo<'a> {
    pub ip: &'a ClientIp,
    pub headers: &'a HeaderMap,
}

/// SessionIssuer.issue: the cookies of a completed sign-in, with a remember-me series when asked.
pub async fn issue_session(
    state: &AppState,
    jar: &mut Cookies,
    user: &AppUser,
    issue_persistent: bool,
    trusted_for_2fa: bool,
    request: RequestInfo<'_>,
) -> AppResult<()> {
    let RequestInfo { ip, headers } = request;
    if issue_persistent {
        let user_agent = headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok());
        let issued = persistent::issue(
            state,
            user,
            trusted_for_2fa,
            user_agent,
            &ip.as_java_string(),
        )
        .await?;
        jar.access_and_refresh(
            &state.jwt,
            &state.jwt.access_token(user),
            &state
                .jwt
                .refresh_token(user, Some(issued.session.series_id)),
            true,
        );
        let remaining = (issued.session.expires_at - state.clock.now())
            .num_seconds()
            .max(0);
        jar.persistent(&issued.cookie_value, u64::try_from(remaining).unwrap_or(0));
    } else {
        jar.access_and_refresh(
            &state.jwt,
            &state.jwt.access_token(user),
            &state.jwt.refresh_token(user, None),
            false,
        );
        // Keep this user's trusted device, drop another identity's cookie.
        if let Some(existing) =
            cookies::read(headers, cookies::PERSISTENT).filter(|c| !c.trim().is_empty())
            && persistent::owner_user_id(state, &existing).await? != Some(user.id)
        {
            jar.clear_persistent();
        }
    }
    tracing::Span::current().record("member_id", user.member_id);
    tracing::info!("signed in");
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    username: Option<String>,
    password: Option<String>,
    #[serde(default, deserialize_with = "null_as_false")]
    remember_me: bool,
}

impl Validate for LoginRequest {
    fn validate(&self, e: &mut Errors) {
        let u = self.username.as_deref();
        e.not_blank("username", u).size("username", u, 0, 50);
        let p = self.password.as_deref();
        e.not_blank("password", p).size("password", p, 0, 128);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MfaRequired {
    mfa_required: bool,
    username: String,
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "login", member_id = tracing::field::Empty))]
pub async fn login(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> AppResult<Response> {
    if state.config.login_rate_limit_enabled
        && !state
            .limits
            .try_consume(&policies::LOGIN, &ip.as_java_string())
    {
        return Ok(Problem::with_detail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many login attempts. Try again in 15 minutes.",
        )
        .into_response());
    }
    let (username, password_plain) = (
        req.username.unwrap_or_default(),
        req.password.unwrap_or_default(),
    );
    let Some(user) = users::find_by_username(&state.db, &username).await? else {
        state.login_timing.burn(&password_plain).await;
        return Err(AppError::BadCredentials);
    };
    if state.config.admin_recovery_enabled && user.role == Role::Admin && !user.activated {
        return Ok(Problem::with_detail(
            StatusCode::FORBIDDEN,
            "Admin recovery mode is active: the password reset link was printed to the server console/logs — open it to set a new password. Remember to set ADMIN_RECOVERY_ENABLED=false before the next restart.",
        )
        .into_response());
    }
    if user.password_hash.trim().is_empty() {
        // matches() against an empty hash returns at once: equalize with the other failures.
        state.login_timing.burn(&password_plain).await;
        return Err(AppError::BadCredentials);
    }
    if !password::matches(&password_plain, &user.password_hash).await {
        return Err(AppError::BadCredentials);
    }
    if !user.activated {
        return Ok(Problem::with_detail(
            StatusCode::FORBIDDEN,
            "Account not activated. Use your activation link to set a password.",
        )
        .into_response());
    }
    let mut jar = cookie_jar(&state).await;
    if users::mfa_enabled(&state.db, user.id).await? {
        let trusted = match cookies::read(&headers, cookies::PERSISTENT) {
            Some(cookie) => persistent::is_trusted_device_for(&state, user.id, &cookie).await?,
            None => false,
        };
        if !trusted {
            // The second factor is outstanding: drop any other identity's session cookies.
            jar.clear_session();
            jar.mfa_challenge(
                &state.jwt,
                &state.jwt.mfa_challenge_token(&user, req.remember_me),
            );
            return Ok((
                jar,
                axum::Json(MfaRequired {
                    mfa_required: true,
                    username: user.username,
                }),
            )
                .into_response());
        }
    }
    issue_session(
        &state,
        &mut jar,
        &user,
        req.remember_me,
        false,
        RequestInfo {
            ip: &ip,
            headers: &headers,
        },
    )
    .await?;
    Ok((jar, user_payload(&user)).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MfaVerifyRequest {
    code: Option<String>,
    trust_device: Option<bool>,
    is_recovery_code: Option<bool>,
}

impl Validate for MfaVerifyRequest {
    fn validate(&self, e: &mut Errors) {
        let c = self.code.as_deref();
        e.not_blank("code", c).size("code", c, 0, 16);
    }
}

fn mfa_verify_rate_limited(mut jar: Cookies) -> Response {
    jar.clear_mfa_challenge();
    let problem = Problem::with_detail(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many verification attempts. Please log in again in 15 minutes.",
    );
    (jar, problem).into_response()
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "mfa_verify", member_id = tracing::field::Empty))]
pub async fn mfa_verify(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(req): Json<MfaVerifyRequest>,
) -> AppResult<Response> {
    let mut jar = cookie_jar(&state).await;
    if !state
        .limits
        .try_consume(&policies::MFA_VERIFY_IP, &ip.as_java_string())
    {
        return Ok(mfa_verify_rate_limited(jar));
    }
    let Some(challenge) = cookies::read(&headers, cookies::MFA_CHALLENGE) else {
        return Ok(
            Problem::with_detail(StatusCode::UNAUTHORIZED, "No MFA challenge in progress")
                .into_response(),
        );
    };
    let Ok(claims) = state.jwt.parse(&challenge) else {
        jar.clear_mfa_challenge();
        return Ok((
            jar,
            Problem::with_detail(StatusCode::UNAUTHORIZED, "Invalid MFA challenge"),
        )
            .into_response());
    };
    if !claims.is(TokenType::MfaChallenge) {
        jar.clear_mfa_challenge();
        return Ok((jar, StatusCode::UNAUTHORIZED).into_response());
    }
    let user = match claims.uid {
        Some(uid) => users::find_by_id(&state.db, uid).await?,
        None => None,
    };
    let Some(user) = user.filter(|u| u.activated && claims.tv == Some(u.token_version)) else {
        jar.clear_mfa_challenge();
        return Ok((
            jar,
            Problem::with_detail(StatusCode::UNAUTHORIZED, "Invalid MFA challenge"),
        )
            .into_response());
    };
    if !state
        .limits
        .try_consume(&policies::MFA_VERIFY, &user.id.to_string())
    {
        return Ok(mfa_verify_rate_limited(jar));
    }
    let recovery = req.is_recovery_code == Some(true);
    if !mfa::verify_totp_or_recovery(&state, &user, &req.code.unwrap_or_default(), recovery).await?
    {
        // 400, not 401: the challenge is still valid, only the code is wrong.
        return Ok(
            Problem::with_detail(StatusCode::BAD_REQUEST, "Invalid verification code")
                .into_response(),
        );
    }
    let remember_me = claims.remember_me == Some(true);
    let trust_device = req.trust_device == Some(true);
    issue_session(
        &state,
        &mut jar,
        &user,
        remember_me || trust_device,
        trust_device,
        RequestInfo {
            ip: &ip,
            headers: &headers,
        },
    )
    .await?;
    jar.clear_mfa_challenge();
    Ok((jar, user_payload(&user)).into_response())
}

fn session_revoked(mut jar: Cookies) -> Response {
    jar.clear_all();
    (
        jar,
        Problem::with_detail(StatusCode::UNAUTHORIZED, "Session revoked"),
    )
        .into_response()
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "refresh"))]
pub async fn refresh(
    State(state): State<AppState>,
    principal: Option<Auth>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let mut jar = cookie_jar(&state).await;
    if let Some(series) = current_series(&headers)
        && !persistent::is_series_active(&state, series).await?
    {
        return Ok(session_revoked(jar));
    }
    if let Some(refresh) = cookies::read(&headers, cookies::REFRESH)
        && let Ok(claims) = state.jwt.parse(&refresh)
        && claims.is(TokenType::Refresh)
    {
        // By the immutable uid, never by the username in sub, which can change or be reused.
        let user = match claims.uid {
            Some(uid) => users::find_by_id(&state.db, uid).await?,
            None => None,
        };
        if let Some(user) = user.filter(|u| claims.tv == Some(u.token_version) && u.activated) {
            let bound = claims.series_id();
            if let Some(series) = bound
                && !persistent::is_series_active(&state, series).await?
            {
                return Ok(session_revoked(jar));
            }
            let verified_series = verified_series_for(&state, &headers, &user).await?;
            let persistent_device = verified_series.is_some();
            let series = bound.or(verified_series);
            renew_session(&state, &mut jar, &user, persistent_device, series);
            return Ok((jar, user_payload(&user)).into_response());
        }
    }
    if let Some(Auth { user, .. }) = principal {
        let verified_series = verified_series_for(&state, &headers, &user).await?;
        let persistent_device = verified_series.is_some();
        renew_session(&state, &mut jar, &user, persistent_device, verified_series);
        return Ok((jar, user_payload(&user)).into_response());
    }
    jar.clear_all();
    Ok((
        jar,
        Problem::with_detail(StatusCode::UNAUTHORIZED, "No refresh token"),
    )
        .into_response())
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "logout"))]
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(cookie) = persistent_cookie(&headers) {
        persistent::revoke_by_cookie(&state, &cookie).await?;
    }
    let mut jar = cookie_jar(&state).await;
    jar.clear_all();
    Ok((jar, StatusCode::NO_CONTENT).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeUsernameRequest {
    new_username: Option<String>,
}

impl Validate for ChangeUsernameRequest {
    fn validate(&self, e: &mut Errors) {
        let u = self.new_username.as_deref();
        e.not_blank("newUsername", u)
            .size("newUsername", u, 3, 50)
            .pattern(
                "newUsername",
                u,
                &USERNAME,
                crate::setup_auth::setup::USERNAME_MESSAGE,
            );
    }
}

#[derive(Serialize)]
struct UsernameResponse {
    username: String,
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "change_username"))]
pub async fn change_username(
    State(state): State<AppState>,
    auth: Auth,
    headers: HeaderMap,
    Json(req): Json<ChangeUsernameRequest>,
) -> AppResult<Response> {
    let mut user = auth.user;
    let new_username = req.new_username.unwrap_or_default().trim().to_owned();
    if new_username == user.username {
        return Ok(axum::Json(UsernameResponse {
            username: user.username,
        })
        .into_response());
    }
    if users::exists_by_username(&state.db, &new_username).await? {
        return Ok(
            Problem::with_detail(StatusCode::CONFLICT, "Username already taken").into_response(),
        );
    }
    let verified_series = verified_series_for(&state, &headers, &user).await?;
    let persistent_device = verified_series.is_some();
    let mut tx = state.db.begin().await?;
    let old_username: String = crate::db::query_scalar(crate::db::sql_any_member!(
        "SELECT username FROM app_user WHERE id = ?1"
    ))
    .bind(user.id)
    .fetch_optional(&mut tx)
    .await?
    .ok_or(AppError::BadCredentials)?;
    if new_username == old_username {
        return Ok(axum::Json(UsernameResponse {
            username: old_username,
        })
        .into_response());
    }
    if users::exists_by_username(&mut tx, &new_username).await? {
        return Ok(
            Problem::with_detail(StatusCode::CONFLICT, "Username already taken").into_response(),
        );
    }
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE app_user SET username = ?1, updated_at = ?3 WHERE id = ?2"
    ))
    .bind(&new_username)
    .bind(user.id)
    .bind(state.clock.now())
    .execute(&mut tx)
    .await?;
    // Clear any stale rows orphaned under the freed username before reassigning this user's rows.
    crate::identity::oauth::apps::forget_principal(&mut tx.as_handle(), &new_username).await?;
    crate::db::query(crate::db::sql!(
        "UPDATE oauth2_authorization SET principal_name = ?1 WHERE principal_name = ?2"
    ))
    .bind(&new_username)
    .bind(&old_username)
    .execute(&mut tx)
    .await?;
    crate::db::query(crate::db::sql!(
        "UPDATE oauth2_authorization_consent SET principal_name = ?1 WHERE principal_name = ?2"
    ))
    .bind(&new_username)
    .bind(&old_username)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    user.username = new_username.clone();
    let mut jar = cookie_jar(&state).await;
    renew_session(&state, &mut jar, &user, persistent_device, verified_series);
    Ok((
        jar,
        axum::Json(UsernameResponse {
            username: new_username,
        }),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePasswordRequest {
    current_password: Option<String>,
    new_password: Option<String>,
}

impl Validate for ChangePasswordRequest {
    fn validate(&self, e: &mut Errors) {
        e.not_blank("currentPassword", self.current_password.as_deref());
        let n = self.new_password.as_deref();
        e.not_blank("newPassword", n).size("newPassword", n, 8, 128);
    }
}

#[derive(Serialize)]
struct MessageResponse {
    message: &'static str,
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "change_password"))]
pub async fn change_password(
    State(state): State<AppState>,
    auth: Auth,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Response> {
    if !state
        .limits
        .try_consume(&policies::CHANGE_PASSWORD, &auth.user.id.to_string())
    {
        return Err(AppError::status(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many password change attempts. Try again in 15 minutes.",
        ));
    }
    let mut user = auth.user;
    if !password::matches(
        &req.current_password.unwrap_or_default(),
        &user.password_hash,
    )
    .await
    {
        return Err(AppError::BadCredentials);
    }
    let hash = password::hash(&req.new_password.unwrap_or_default()).await?;
    let mut tx = state.db.begin().await?;
    user.token_version = crate::db::query_scalar(
        crate::db::sql_any_member!("UPDATE app_user SET password_hash = ?1, token_version = token_version + 1, updated_at = ?3 \
         WHERE id = ?2 RETURNING token_version"),
    )
    .bind(&hash)
    .bind(user.id)
    .bind(state.clock.now())
    .fetch_one(&mut tx)
    .await?;
    // The user id is that of the user signing in or changing their own password.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE persistent_session SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL"
    ))
    .bind(state.clock.now())
    .bind(user.id)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    let mut jar = cookie_jar(&state).await;
    renew_session(&state, &mut jar, &user, false, None);
    jar.clear_persistent();
    Ok((
        jar,
        axum::Json(MessageResponse {
            message: "Password updated successfully",
        }),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivationRequest {
    password: Option<String>,
}

impl Validate for ActivationRequest {
    fn validate(&self, e: &mut Errors) {
        let p = self.password.as_deref();
        e.not_blank("password", p).size("password", p, 8, 128);
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

fn plain_error(message: &'static str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(ErrorBody { error: message }),
    )
        .into_response()
}

#[tracing::instrument(name = "auth", skip_all, fields(step = "activate"))]
pub async fn activate(
    State(state): State<AppState>,
    ip: ClientIp,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(req): Json<ActivationRequest>,
) -> AppResult<Response> {
    // Only the administrator recovery hands out these links: a token left from a former member
    // invitation opens nothing.
    let user = users::find_by_activation_token(&state.db, &token)
        .await?
        .filter(|u| u.role == Role::Admin)
        .ok_or(AppError::BadCredentials)?;
    if user
        .activation_token_expires
        .is_some_and(|e| e < state.clock.now())
    {
        return Ok(plain_error("Activation token has expired"));
    }
    let hash = password::hash(&req.password.unwrap_or_default()).await?;
    let ctx = AuditContext {
        ip: &ip.as_java_string(),
        user_agent: headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok()),
    };
    match complete_invitation(&state, &token, &hash, &ctx).await? {
        Invitation::Activated => Ok(axum::Json(MessageResponse {
            message: "Account activated successfully",
        })
        .into_response()),
        Invitation::Expired => Ok(plain_error("Activation token has expired")),
        Invitation::Unknown => Err(AppError::BadCredentials),
    }
}

pub enum Invitation {
    Activated,
    Unknown,
    Expired,
}

/// ActivationService.completeInvitation: checks the token again inside the transaction.
pub async fn complete_invitation(
    state: &AppState,
    token: &str,
    hash: &str,
    ctx: &AuditContext<'_>,
) -> AppResult<Invitation> {
    let mut tx = state.db.begin().await?;
    let Some(user) = users::find_by_activation_token(&mut tx, token)
        .await?
        .filter(|u| u.role == Role::Admin)
    else {
        return Ok(Invitation::Unknown);
    };
    if user
        .activation_token_expires
        .is_some_and(|e| e < state.clock.now())
    {
        return Ok(Invitation::Expired);
    }
    crate::db::query(
        crate::db::sql_any_member!("UPDATE app_user SET password_hash = ?1, activation_token = NULL, activation_token_expires = NULL, \
         is_activated = true, acknowledged_warning = true, token_version = token_version + 1, updated_at = ?3 WHERE id = ?2"),
    )
    .bind(hash)
    .bind(user.id)
    .bind(state.clock.now())
    .execute(&mut tx)
    .await?;
    // The user id is that of the user signing in or changing their own password.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE persistent_session SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL"
    ))
    .bind(state.clock.now())
    .bind(user.id)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    audit::record(
        state,
        "admin.recovery.completed",
        Some(&user.username),
        ctx,
        None,
    )
    .await;
    Ok(Invitation::Activated)
}
