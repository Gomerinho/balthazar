//! ReAuthService.verify: the TOTP code when 2FA is on, else the password.

use http::StatusCode;
use serde::Deserialize;

use crate::AppState;
use crate::auth::users;
use crate::auth::{AppUser, password};
use crate::error::{AppError, AppResult, Problem};
use crate::ledger::sync_values::java_is_blank;
use crate::setup_auth::mfa;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReAuth {
    password: Option<String>,
    totp_code: Option<String>,
}

/// GlobalExceptionHandler.handleReAuthFailed.
fn failed(message: &str) -> AppError {
    AppError::Problem(
        Problem::with_detail(StatusCode::UNAUTHORIZED, message)
            .title("REAUTH_FAILED")
            .code("REAUTH_FAILED"),
    )
}

fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !java_is_blank(v))
}

pub(crate) async fn verify(
    state: &AppState,
    user: &AppUser,
    re_auth: Option<&ReAuth>,
) -> AppResult<()> {
    let Some(re_auth) = re_auth else {
        return Err(failed("re-auth payload missing"));
    };
    if users::mfa_enabled(&state.db, user.id).await? {
        let Some(code) = present(re_auth.totp_code.as_deref()) else {
            return Err(failed("totp required"));
        };
        if !mfa::verify_totp(state, user, code).await? {
            return Err(failed("invalid totp"));
        }
    } else {
        let Some(plain) = present(re_auth.password.as_deref()) else {
            return Err(failed("password required"));
        };
        if !password::matches(plain, &user.password_hash).await {
            return Err(failed("invalid password"));
        }
    }
    Ok(())
}
