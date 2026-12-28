//! FamilyMemberRepository: member lookups.

use super::model::FamilyMember;
use crate::db::DbExec;
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, display_name, avatar_color, is_managed, created_at";

pub async fn find_by_id<'e>(
    db: impl DbExec<'e>,
    id: i64,
) -> crate::db::Result<Option<FamilyMember>> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM family_member WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

/// Every member, oldest first.
pub async fn find_all<'e>(db: impl DbExec<'e>) -> crate::db::Result<Vec<FamilyMember>> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM family_member ORDER BY created_at, id"
    ))
    .fetch_all(db)
    .await
}

/// Managed profiles (no login of their own), or independent members.
pub async fn find_by_managed<'e>(
    db: impl DbExec<'e>,
    managed: bool,
) -> crate::db::Result<Vec<FamilyMember>> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM family_member WHERE is_managed = ?1 ORDER BY id"
    ))
    .bind(managed)
    .fetch_all(db)
    .await
}

/// The member, or the 404 "Family member not found".
pub async fn find_or_throw<'e>(db: impl DbExec<'e>, member_id: i64) -> AppResult<FamilyMember> {
    find(db, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Family member not found".to_owned()))
}

pub async fn find<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> crate::db::Result<Option<FamilyMember>> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM family_member WHERE id = ?1"
    ))
    .bind(member_id)
    .fetch_optional(db)
    .await
}
