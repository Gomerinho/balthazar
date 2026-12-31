//! The reads of the price aliases: a line without a price of its own follows another instrument's
//! price, one to one. Valuation, charts and the price jobs read them here.

use std::collections::HashMap;

use crate::db::{self, DbExec, DbFromRow};
use crate::error::AppResult;
use crate::ledger::sync_values::java_trim;

#[derive(Debug, Clone, PartialEq, DbFromRow)]
pub(crate) struct PriceAlias {
    pub id: i64,
    ticker: String,
    pub target: String,
}

const COLUMNS: &str = "id, ticker, target";

/// The member's aliases, line ticker (upper-cased) to the instrument it follows.
pub async fn aliases_of<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> db::Result<HashMap<String, String>> {
    let rows: Vec<PriceAlias> = db::query_as(&format!(
        "SELECT {COLUMNS} FROM price_alias WHERE member_id = ?1 ORDER BY id"
    ))
    .bind(member_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|a| (a.ticker.to_uppercase(), a.target.to_uppercase()))
        .collect())
}

/// The instrument a member's line follows, upper-cased, if any.
pub async fn target_of<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    ticker: &str,
) -> db::Result<Option<String>> {
    Ok(find(db, member_id, &java_trim(ticker).to_uppercase())
        .await?
        .map(|a| a.target.to_uppercase()))
}

/// Every instrument some alias follows, upper-cased and deduplicated, for the price backfill.
pub async fn all_targets<'e>(db: impl DbExec<'e>) -> db::Result<Vec<String>> {
    let targets: Vec<String> = db::query_scalar(db::sql_any_member!(
        "SELECT DISTINCT target FROM price_alias ORDER BY target"
    ))
    .fetch_all(db)
    .await?;
    let mut upper: Vec<String> = targets.into_iter().map(|t| t.to_uppercase()).collect();
    upper.sort();
    upper.dedup();
    Ok(upper)
}

/// Keep the verified ticker with its target. The chart key can be the holding's ISIN,
/// while the provider and the daily store know this line by ticker.
pub(crate) struct ChartAlias {
    pub ticker: String,
    pub target: String,
}

/// A named line must be held under the chart key. Older callers without an account
/// continue to get the requested instrument's own prices only.
pub(crate) async fn followed_for_chart(
    conn: &mut db::DbHandle<'_>,
    member_id: i64,
    key: &str,
    account_id: Option<i64>,
    line: Option<&str>,
) -> AppResult<Option<ChartAlias>> {
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let upper = java_trim(key).to_uppercase();
    let line = line.map_or_default(|l| java_trim(l).to_uppercase());
    // Read access, the holding and its alias in one statement. A revoked share must never
    // authorize a later lookup. No account row means 404, a readable account with no matching
    // holding or alias returns NULL. An ISIN can match the chart key but never grants access
    // to the alias of a different line whose ticker happens to equal that ISIN.
    // For any member: the owner, or whoever holds a share, as the condition says.
    let row: Option<(Option<String>, Option<String>)> = db::query_as(db::sql_any_member!(
        "SELECT p.ticker, p.target FROM account a \
         LEFT JOIN account_holding h ON h.account_id = a.id \
             AND (upper(h.ticker) = ?3 OR upper(h.isin) = ?3) \
             AND (?4 = '' OR upper(h.ticker) = ?4) \
         LEFT JOIN price_alias p ON p.member_id = a.member_id AND p.ticker = upper(h.ticker) \
         WHERE a.id = ?1 AND a.deleted_at IS NULL \
         AND (a.member_id = ?2 OR EXISTS (SELECT 1 FROM account_ownership o \
              WHERE o.account_id = a.id AND o.member_id = ?2 AND o.share_percent > 0)) \
         ORDER BY (p.target IS NULL), h.id LIMIT 1"
    ))
    .bind(account_id)
    .bind(member_id)
    .bind(upper)
    .bind(line)
    .fetch_optional(&mut *conn)
    .await?;
    let (ticker, target) = row.ok_or_else(crate::ledger::accounts::account_not_found)?;
    Ok(ticker
        .zip(target)
        .map(|(ticker, target)| ChartAlias { ticker, target }))
}

pub(crate) async fn find<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    ticker: &str,
) -> db::Result<Option<PriceAlias>> {
    db::query_as(&format!(
        "SELECT {COLUMNS} FROM price_alias WHERE member_id = ?1 AND ticker = ?2"
    ))
    .bind(member_id)
    .bind(ticker)
    .fetch_optional(db)
    .await
}
