//! BalanceSnapshotRepository and the snapshot writes that need no valuation. The writes that
//! derive the invested amount or convert a native balance are in valuation.rs.

use std::collections::HashMap;

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::model::{BalanceSnapshot, SNAPSHOT_COLUMNS, SNAPSHOT_RETURNING, SnapshotSource};
use crate::db::{DbExec, DbFromRow};

fn select(filter: &str) -> String {
    format!("SELECT {SNAPSHOT_COLUMNS} FROM balance_snapshot s WHERE {filter}")
}

pub async fn find_by_account_and_date<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
) -> crate::db::Result<Option<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&select("s.account_id = ?1 AND s.date = ?2"))
        .bind(account_id)
        .bind(date)
        .fetch_optional(db)
        .await
}

/// Batched counterpart of [`find_by_account_and_date`]: the snapshot on `date` for each account
/// in `account_ids` that has one, keyed by `account_id`.
pub async fn find_by_accounts_and_date<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
    date: NaiveDate,
) -> crate::db::Result<HashMap<i64, BalanceSnapshot>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    let rows: Vec<BalanceSnapshot> = crate::db::query_as(&select(
        "s.account_id IN (SELECT value FROM json_each(?1)) AND s.date = ?2",
    ))
    .bind(account_ids)
    .bind(date)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| (r.account_id, r)).collect())
}

pub async fn find_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!("{} ORDER BY s.date", select("s.account_id = ?1")))
        .bind(account_id)
        .fetch_all(db)
        .await
}

/// Batched counterpart of [`find_by_account`]: all snapshots of `account_ids`, ordered by
/// `account_id` then `date`.
pub async fn find_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "{} ORDER BY s.account_id, s.date",
        select("s.account_id IN (SELECT value FROM json_each(?1))")
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}

/// Rows of the account dated within [from, to], oldest first.
pub async fn find_by_account_between<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "{} ORDER BY s.date",
        select("s.account_id = ?1 AND s.date BETWEEN ?2 AND ?3")
    ))
    .bind(account_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// Rows of the account dated from on, oldest first, without the days carried back before a property
/// or a loan was added (purchase_history).
pub async fn find_recent_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: NaiveDate,
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "{} ORDER BY s.date",
        select("s.account_id = ?1 AND s.date >= ?2 AND s.carried_back = FALSE")
    ))
    .bind(account_id)
    .bind(from)
    .fetch_all(db)
    .await
}

pub async fn find_latest_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> crate::db::Result<Option<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "{} ORDER BY s.date DESC LIMIT 1",
        select("s.account_id = ?1")
    ))
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// The newest row dated on or before date, optionally of one source only.
pub async fn find_latest_on_or_before<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    source: Option<SnapshotSource>,
) -> crate::db::Result<Option<BalanceSnapshot>> {
    Ok(
        find_latest_on_or_before_many(db, &[account_id], date, source)
            .await?
            .into_iter()
            .next(),
    )
}

/// Batched counterpart of [`find_latest_on_or_before`]: the newest row dated on or before
/// `date` (optionally of one source only) for each account in `account_ids`, in one round-trip.
pub async fn find_latest_on_or_before_many<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
    date: NaiveDate,
    source: Option<SnapshotSource>,
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    // ROW_NUMBER rather than DISTINCT ON: SQLite has no DISTINCT ON.
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM (\
         SELECT *, ROW_NUMBER() OVER (PARTITION BY s.account_id ORDER BY s.date DESC) AS rn \
         FROM balance_snapshot s \
         WHERE s.account_id IN (SELECT value FROM json_each(?1)) AND s.date <= ?2 AND (?3 IS NULL OR s.source = ?3)\
         ) s WHERE s.rn = 1 ORDER BY s.account_id"
    ))
    .bind(account_ids)
    .bind(date)
    .bind(source)
    .fetch_all(db)
    .await
}

/// One account's day in the forward-fill series (findForwardFillData*).
#[derive(Debug, Clone, PartialEq, DbFromRow)]
pub struct SnapshotPoint {
    pub account_id: i64,
    pub date: NaiveDate,
    pub balance: Decimal,
    pub invested_amount: Decimal,
}

/// The last point before `from` of each account given: one index lookup each, even for long
/// histories.
pub async fn latest_before<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
    from: NaiveDate,
) -> crate::db::Result<Vec<SnapshotPoint>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if let [id] = ids {
        // One account needs only a direct lookup in the (account_id, date) index.
        // The callers pass accounts they checked for their member, or serve everyone.
        return crate::db::query_as(crate::db::sql_any_member!(
            "SELECT account_id, date, balance, invested_amount FROM balance_snapshot \
             WHERE account_id = ?1 AND date < ?2 ORDER BY date DESC LIMIT 1"
        ))
        .bind(*id)
        .bind(from)
        .fetch_all(db)
        .await;
    }
    crate::db::query_as(crate::db::sql_any_member!(
        "SELECT s.account_id, s.date, s.balance, s.invested_amount FROM account a \
         JOIN balance_snapshot s ON s.id = (SELECT b.id FROM balance_snapshot b \
         WHERE b.account_id = a.id AND b.date < ?2 ORDER BY b.date DESC LIMIT 1) \
         WHERE a.id IN (SELECT value FROM json_each(?1))"
    ))
    .bind(ids)
    .bind(from)
    .fetch_all(db)
    .await
}

/// Every row dated from on, of the given accounts or of all, ordered by account then date.
pub async fn forward_fill_data<'e>(
    db: impl DbExec<'e>,
    from: NaiveDate,
    account_ids: Option<&[i64]>,
) -> crate::db::Result<Vec<SnapshotPoint>> {
    // Two statements, not `(?2 IS NULL OR account_id IN ...)`: the disjunction keeps SQLite off the
    // (account_id, date) index.
    match account_ids {
        Some([]) => Ok(Vec::new()),
        Some(ids) => {
            // The callers pass accounts they checked for their member, or serve everyone.
            crate::db::query_as(crate::db::sql_any_member!(
                "SELECT account_id, date, balance, invested_amount FROM balance_snapshot \
                 WHERE account_id IN (SELECT value FROM json_each(?1)) AND date >= ?2 ORDER BY account_id, date"
            ))
            .bind(ids)
            .bind(from)
            .fetch_all(db)
            .await
        }
        None => {
            crate::db::query_as(crate::db::sql_any_member!(
                "SELECT account_id, date, balance, invested_amount FROM balance_snapshot \
                 WHERE date >= ?1 ORDER BY account_id, date"
            ))
            .bind(from)
            .fetch_all(db)
            .await
        }
    }
}

/// Writes the balance of a row only while it is still DERIVED: a row marked MANUAL since it was
/// read (by another instance) is left alone. Returns whether the row was written.
pub async fn update_derived_balance<'e>(
    db: impl DbExec<'e>,
    id: i64,
    balance: Decimal,
) -> crate::db::Result<bool> {
    // The callers pass accounts they checked for their member, or serve everyone.
    let done = crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET balance = ?2 WHERE id = ?1 AND source = 'DERIVED'"
    ))
    .bind(id)
    .bind(balance)
    .execute(db)
    .await?;
    Ok(done == 1)
}

/// Writes balance and invested amount over the day's row if there is one and it is DERIVED: a
/// MANUAL statement is left alone.
pub async fn update_derived_amounts<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    balance: Decimal,
    invested_amount: Decimal,
) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET balance = ?3, invested_amount = ?4 \
         WHERE account_id = ?1 AND date = ?2 AND source = 'DERIVED'"
    ))
    .bind(account_id)
    .bind(date)
    .bind(balance)
    .bind(invested_amount)
    .execute(db)
    .await?;
    Ok(())
}

/// Writes balance and invested amount over an existing row, leaving its source alone.
pub async fn update_amounts<'e>(
    db: impl DbExec<'e>,
    id: i64,
    balance: Decimal,
    invested_amount: Decimal,
) -> crate::db::Result<BalanceSnapshot> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "UPDATE balance_snapshot SET balance = ?2, invested_amount = ?3 WHERE id = ?1 \
         RETURNING {SNAPSHOT_RETURNING}"
    ))
    .bind(id)
    .bind(balance)
    .bind(invested_amount)
    .fetch_one(db)
    .await
}

/// The columns of a new row; the entity defaults are DERIVED with no native balance.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSnapshot {
    pub account_id: i64,
    pub date: NaiveDate,
    pub balance: Decimal,
    pub invested_amount: Decimal,
    pub source: SnapshotSource,
    pub native_balance: Option<Decimal>,
    pub statement_entered_at: Option<DateTime<Utc>>,
}

impl NewSnapshot {
    pub fn derived(account_id: i64, date: NaiveDate, balance: Decimal, invested: Decimal) -> Self {
        Self {
            account_id,
            date,
            balance,
            invested_amount: invested,
            source: SnapshotSource::Derived,
            native_balance: None,
            statement_entered_at: None,
        }
    }
}

pub async fn insert<'e>(
    db: impl DbExec<'e>,
    snapshot: &NewSnapshot,
    now: DateTime<Utc>,
) -> crate::db::Result<BalanceSnapshot> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, \
         native_balance, statement_entered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
         RETURNING {SNAPSHOT_RETURNING}"
    ))
    .bind(snapshot.account_id)
    .bind(snapshot.date)
    .bind(snapshot.balance)
    .bind(snapshot.invested_amount)
    .bind(now)
    .bind(snapshot.source)
    .bind(snapshot.native_balance)
    .bind(snapshot.statement_entered_at)
    .fetch_one(db)
    .await
}

/// Inserts a snapshot only when no row exists for that (account_id, date): a same-date row is
/// better evidence. Returns how many rows were written (0 or 1).
pub async fn insert_if_absent<'e>(
    db: impl DbExec<'e>,
    snapshot: &NewSnapshot,
    now: DateTime<Utc>,
) -> crate::db::Result<u64> {
    crate::db::query(
        // The callers pass accounts they checked for their member, or serve everyone.
        crate::db::sql_any_member!("INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, \
         native_balance, statement_entered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
         ON CONFLICT (account_id, date) DO NOTHING"),
    )
    .bind(snapshot.account_id)
    .bind(snapshot.date)
    .bind(snapshot.balance)
    .bind(snapshot.invested_amount)
    .bind(now)
    .bind(snapshot.source)
    .bind(snapshot.native_balance)
    .bind(snapshot.statement_entered_at)
    .execute(db)
    .await
}

/// Inserts a batch of snapshots only where no row exists for `(account_id, date)`.
/// Chunked to stay well under SQLite's bind-parameter limit while avoiding
/// one SQL round-trip per reconstructed day. Returns the total number of rows written.
pub async fn insert_if_absent_batch(
    conn: &mut DbHandle<'_>,
    snapshots: &[NewSnapshot],
    now: DateTime<Utc>,
) -> crate::db::Result<u64> {
    if snapshots.is_empty() {
        return Ok(0);
    }
    // 100 rows x 8 columns = 800 bind parameters (< SQLite's historical 999 parameter limit).
    const CHUNK_SIZE: usize = 100;
    let mut written = 0u64;
    for chunk in snapshots.chunks(CHUNK_SIZE) {
        let sql = format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, \
             native_balance, statement_entered_at) VALUES {} ON CONFLICT (account_id, date) DO NOTHING",
            crate::db::values_list(chunk.len(), 8)
        );
        // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
        let mut query = crate::db::query(&sql);
        for snapshot in chunk {
            query = query
                .bind(snapshot.account_id)
                .bind(snapshot.date)
                .bind(snapshot.balance)
                .bind(snapshot.invested_amount)
                .bind(now)
                .bind(snapshot.source)
                .bind(snapshot.native_balance)
                .bind(snapshot.statement_entered_at);
        }
        written += query.execute(&mut *conn).await?;
    }
    Ok(written)
}

/// Dates the day's DERIVED point at `now`: [`upsert`] rewrites a point in place and leaves the
/// instant of its first figure. Taking the account over by hand reads that instant to tell the rows
/// the figure counts from those booked after it.
pub async fn record_anew<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET created_at = ?3 \
         WHERE account_id = ?1 AND date = ?2 AND source = 'DERIVED'"
    ))
    .bind(account_id)
    .bind(date)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Writes the native figure of a MANUAL row and the instant it was typed.
pub async fn set_native_balance<'e>(
    db: impl DbExec<'e>,
    id: i64,
    native_balance: Decimal,
    entered_at: DateTime<Utc>,
) -> crate::db::Result<BalanceSnapshot> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "UPDATE balance_snapshot SET native_balance = ?2, statement_entered_at = ?3 WHERE id = ?1 \
         RETURNING {SNAPSHOT_RETURNING}"
    ))
    .bind(id)
    .bind(native_balance)
    .bind(entered_at)
    .fetch_one(db)
    .await
}

/// Marks a statement as the balance its account was added with.
pub async fn mark_opening<'e>(db: impl DbExec<'e>, id: i64) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET opening = 'GIVEN' WHERE id = ?1"
    ))
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// The member typed another figure over the statement. Any but the opening stays as it is.
pub async fn mark_corrected<'e>(db: impl DbExec<'e>, id: i64) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET opening = 'CORRECTED' WHERE id = ?1 AND opening IS NOT NULL"
    ))
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Writes the day's opening statement over its point, unless the member typed a statement that day.
pub async fn open<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    balance: Decimal,
    invested_amount: Decimal,
    native: Decimal,
    now: DateTime<Utc>,
) -> crate::db::Result<()> {
    crate::db::query(
        // The callers pass accounts they checked for their member, or serve everyone.
        crate::db::sql_any_member!("INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, \
         native_balance, statement_entered_at, opening) VALUES (?1, ?2, ?3, ?4, ?5, 'MANUAL', ?6, ?7, 'GIVEN') \
         ON CONFLICT (account_id, date) DO UPDATE SET balance = EXCLUDED.balance, \
         invested_amount = EXCLUDED.invested_amount, source = EXCLUDED.source, \
         native_balance = EXCLUDED.native_balance, \
         statement_entered_at = EXCLUDED.statement_entered_at, opening = EXCLUDED.opening, \
         carried_back = FALSE WHERE balance_snapshot.source = 'DERIVED'"),
    )
    .bind(account_id)
    .bind(date)
    .bind(balance)
    .bind(invested_amount)
    .bind(now)
    .bind(native)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The balance the account was added with, while it is still a statement, then those a source gave
/// since the member corrected it.
pub async fn find_openings<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> crate::db::Result<Vec<BalanceSnapshot>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM balance_snapshot s \
         WHERE s.account_id = ?1 AND s.opening IS NOT NULL ORDER BY s.date"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// Makes the balance the account was added with a plain point again, for a source that brings its
/// own balance: a file or a sync mapped onto the account. One the member corrected stays the opening,
/// and one typed on a later day takes its place: the days before still lead up to it.
/// `keep` leaves it the balance of its day ([`BalanceSnapshot::is_given`]): a source without the
/// whole ledger cannot draw that day again.
pub async fn forget_opening(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    today: NaiveDate,
    keep: bool,
) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    let forgotten: Vec<NaiveDate> = crate::db::query_scalar(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET source = 'DERIVED', native_balance = NULL, \
         statement_entered_at = CASE WHEN ?2 THEN statement_entered_at END, opening = NULL \
         WHERE account_id = ?1 AND opening = 'GIVEN' RETURNING date"
    ))
    .bind(account_id)
    .bind(keep)
    .fetch_all(&mut *conn)
    .await?;
    let Some(day) = forgotten.into_iter().min() else {
        return Ok(());
    };
    if !find_openings(&mut *conn, account_id).await?.is_empty() {
        return Ok(());
    }
    crate::db::query(crate::db::sql_any_member!(
        "UPDATE balance_snapshot SET opening = 'CORRECTED' WHERE id = (\
         SELECT id FROM balance_snapshot WHERE account_id = ?1 AND source = 'MANUAL' \
         AND date > ?2 AND date <= ?3 ORDER BY date LIMIT 1)"
    ))
    .bind(account_id)
    .bind(day)
    .bind(today)
    .execute(conn)
    .await?;
    Ok(())
}

/// For an account that is valued or follows a schedule from now on: the balance it was added with is
/// a point, and one the member typed since a statement like any other.
pub async fn close_opening<'e>(db: impl DbExec<'e>, account_id: i64) -> crate::db::Result<()> {
    crate::db::query(
        // The callers pass accounts they checked for their member, or serve everyone.
        crate::db::sql_any_member!("UPDATE balance_snapshot SET \
         source = CASE WHEN opening = 'GIVEN' THEN 'DERIVED' ELSE source END, \
         native_balance = CASE WHEN opening = 'GIVEN' THEN NULL ELSE native_balance END, \
         statement_entered_at = CASE WHEN opening = 'GIVEN' THEN NULL ELSE statement_entered_at END, \
         opening = NULL WHERE account_id = ?1 AND opening IS NOT NULL"),
    )
    .bind(account_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete<'e>(db: impl DbExec<'e>, id: i64) -> crate::db::Result<()> {
    // The callers pass accounts they checked for their member, or serve everyone.
    crate::db::query(crate::db::sql_any_member!(
        "DELETE FROM balance_snapshot WHERE id = ?1"
    ))
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// AccountService.upsertSnapshot(account, balance, invested, date): updates the day's row in
/// place, whatever its source, or creates a DERIVED one. A day written here is the account's
/// own, no longer a carried-back one (purchase_history).
pub async fn upsert(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    balance: Decimal,
    invested_amount: Decimal,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> crate::db::Result<BalanceSnapshot> {
    // One atomic statement: a sync and the daily snapshot job writing the same day no longer
    // collide on balance_snapshot_account_id_date_key.
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    crate::db::query_as(&format!(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'DERIVED') \
         ON CONFLICT (account_id, date) DO UPDATE \
         SET balance = EXCLUDED.balance, invested_amount = EXCLUDED.invested_amount, \
         carried_back = FALSE \
         RETURNING {SNAPSHOT_RETURNING}"
    ))
    .bind(account_id)
    .bind(date)
    .bind(balance)
    .bind(invested_amount)
    .bind(now)
    .fetch_one(&mut *conn)
    .await
}
