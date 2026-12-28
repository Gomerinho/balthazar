//! AdminMfaController: an admin resets another member's second factor; never their own.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::auth::{Auth, users};
use crate::error::{AppError, AppResult};
use crate::http::json::Path;

pub async fn force_disable_mfa(
    State(state): State<AppState>,
    auth: Auth,
    Path(member_id): Path<i64>,
) -> AppResult<Response> {
    let target = users::find_by_member_id(&state.db, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Member not found".into()))?;
    if target.id == auth.user.id {
        return Ok(StatusCode::FORBIDDEN.into_response());
    }
    let mut tx = state.db.begin().await?;
    crate::db::query(crate::db::sql!(
        "DELETE FROM user_mfa_recovery_code \
         WHERE user_mfa_id IN (SELECT id FROM user_mfa WHERE user_id = ?1)"
    ))
    .bind(target.id)
    .execute(&mut tx)
    .await?;
    crate::db::query(crate::db::sql!("DELETE FROM user_mfa WHERE user_id = ?1"))
        .bind(target.id)
        .execute(&mut tx)
        .await?;
    // Trusted devices were issued under the revoked MFA policy, so they go too.
    crate::db::query(crate::db::sql!(
        "UPDATE persistent_session SET revoked_at = ?1 WHERE user_id = ?2 AND revoked_at IS NULL"
    ))
    .bind(state.clock.now())
    .bind(target.id)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
