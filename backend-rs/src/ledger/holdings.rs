//! AccountHoldingRepository and AccountService.upsertHolding / pruneHoldings.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::db::{self, DbHandle};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use super::accounts;
use super::instrument::is_isin;
use super::model::{AccountHolding, AccountType, HOLDING_COLUMNS, HOLDING_RETURNING, HoldingDraft};
use crate::db::DbExec;
use crate::error::AppResult;

fn select(filter: &str) -> String {
    format!("SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE {filter}")
}

/// findByAccount_Id, in id order.
pub async fn find_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> db::Result<Vec<AccountHolding>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    db::query_as(&format!("{} ORDER BY h.id", select("h.account_id = ?1")))
        .bind(account_id)
        .fetch_all(db)
        .await
}

/// Holdings for a batch of accounts in one query, grouped by account id in id order.
pub async fn find_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> db::Result<HashMap<i64, Vec<AccountHolding>>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    let rows: Vec<AccountHolding> = db::query_as(&format!(
        "{} ORDER BY h.account_id, h.id",
        select("h.account_id IN (SELECT value FROM json_each(?1))")
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    let mut by_account: HashMap<i64, Vec<AccountHolding>> = HashMap::new();
    for row in rows {
        by_account.entry(row.account_id).or_default().push(row);
    }
    Ok(by_account)
}

/// The accounts among `account_ids` that hold at least one line, whatever its quantity: the
/// dashboard's `has_holdings` test, without loading the lines.
pub async fn account_ids_with_holdings<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> db::Result<HashSet<i64>> {
    if account_ids.is_empty() {
        return Ok(HashSet::new());
    }
    // The callers pass accounts they checked for their member, or serve everyone.
    let ids: Vec<i64> = db::query_scalar(db::sql_any_member!(
        "SELECT DISTINCT h.account_id FROM account_holding h WHERE h.account_id IN (SELECT value FROM json_each(?1))"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().collect())
}

pub async fn find_by_account_and_ticker<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    ticker: &str,
) -> db::Result<Option<AccountHolding>> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    db::query_as(&format!(
        "{} ORDER BY h.id LIMIT 1",
        select("h.account_id = ?1 AND h.ticker = ?2")
    ))
    .bind(account_id)
    .bind(ticker)
    .fetch_optional(db)
    .await
}

/// Positions with a positive quantity on live accounts among account_ids.
pub async fn find_positive_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> db::Result<Vec<AccountHolding>> {
    let qty_pred = "dec_cmp(h.quantity, '0') > 0";
    // allowed(any-member): the caller found these accounts from its member
    db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE a.id IN (SELECT value FROM json_each(?1)) AND a.deleted_at IS NULL AND {qty_pred} ORDER BY h.id"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}

/// Distinct tickers held on live accounts: all, of one type, or outside one type.
pub async fn distinct_tickers<'e>(
    db: impl DbExec<'e>,
    account_type: Option<(AccountType, bool)>,
) -> db::Result<Vec<String>> {
    let filter = match account_type {
        None => String::new(),
        Some((_, false)) => " AND a.type = ?1".to_owned(),
        Some((_, true)) => " AND a.type <> ?1".to_owned(),
    };
    let sql = format!(
        "SELECT DISTINCT h.ticker FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.ticker IS NOT NULL AND a.deleted_at IS NULL{filter} ORDER BY h.ticker"
    );
    // allowed(any-member): the price jobs quote the lines of every member
    let query = db::query_scalar(&sql);
    match account_type {
        Some((t, _)) => query.bind(t).fetch_all(db).await,
        None => query.fetch_all(db).await,
    }
}

/// distinct_tickers(db, None) without the lines of accounts never priced from market quotes
/// (providers::NEVER_MARKET_PRICED and synced Linxea contracts): their fund codes are quoted
/// nowhere. Their ISINs stay in distinct_isins, whose history the holding chart shows.
pub async fn distinct_market_priced_tickers<'e>(db: impl DbExec<'e>) -> db::Result<Vec<String>> {
    // allowed(provider-label): at worst a renamed account asks for quotes that do not exist
    // (`NEVER_MARKET_PRICED`)
    db::query_scalar(db::sql_any_member!(
        "SELECT DISTINCT h.ticker FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.ticker IS NOT NULL AND a.deleted_at IS NULL \
         AND (a.provider IS NULL OR NOT (a.provider IN (SELECT value FROM json_each(?1)))) \
         AND (a.is_manual = true OR a.external_account_id IS NULL \
              OR SUBSTR(a.external_account_id, 1, LENGTH(?2)) <> ?2) \
         ORDER BY h.ticker"
    ))
    .bind(super::providers::NEVER_MARKET_PRICED)
    .bind(super::model::LINXEA_EXTERNAL_ID_PREFIX)
    .fetch_all(db)
    .await
}

/// Distinct ISINs held on live non-crypto accounts: the lines priced by ISIN (#701).
pub async fn distinct_isins<'e>(db: impl DbExec<'e>) -> db::Result<Vec<String>> {
    db::query_scalar(db::sql_any_member!(
        "SELECT DISTINCT h.isin FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.isin IS NOT NULL AND a.deleted_at IS NULL AND a.type <> ?1 \
         ORDER BY h.isin"
    ))
    .bind(AccountType::Crypto)
    .fetch_all(db)
    .await
}

/// The ISIN of every held ticker, upper-cased, outside crypto accounts.
pub async fn isins_by_ticker<'e>(db: impl DbExec<'e>) -> db::Result<HashMap<String, String>> {
    // Two listings of one ticker: the last ISIN in order, the same one on every pass.
    let rows: Vec<(String, String)> = db::query_as(db::sql_any_member!(
        "SELECT DISTINCT UPPER(TRIM(h.ticker)), h.isin FROM account_holding h \
         JOIN account a ON a.id = h.account_id \
         WHERE h.isin IS NOT NULL AND a.deleted_at IS NULL AND a.type <> ?1 \
         ORDER BY h.isin"
    ))
    .bind(AccountType::Crypto)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Remembers that `ticker` names the instrument `isin` (#703), filling the ISIN of a
/// security_profile row that has none, or seeding a row with that identity only. The ISIN must
/// be normalised. A ticker that already names another ISIN keeps it: the first ISIN recorded
/// for a ticker wins (security_profile.ticker is unique).
pub async fn record_ticker_isin<'e>(
    db: impl DbExec<'e>,
    ticker: &str,
    isin: &str,
    now: DateTime<Utc>,
) -> db::Result<()> {
    db::query(db::sql!(
        "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
         VALUES (?1, 'UNKNOWN', ?2, 'NEVER_FETCHED', ?3, ?3) \
         ON CONFLICT (ticker) DO UPDATE SET isin = EXCLUDED.isin, updated_at = EXCLUDED.updated_at \
         WHERE security_profile.isin IS NULL"
    ))
    .bind(ticker.to_uppercase())
    .bind(isin)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Records each pair with `record_ticker_isin`, a blank ticker or a text that is no ISIN left out.
/// Never fails the caller: reference data the next sync supplies again. A caller inside a write
/// transaction passes it, so SQLite's single writer is not waited for twice.
pub async fn record_ticker_isins(
    conn: &mut DbHandle<'_>,
    isin_by_ticker: &BTreeMap<String, String>,
    now: DateTime<Utc>,
) {
    for (ticker, isin) in isin_by_ticker {
        if ticker.trim().is_empty() || !is_isin(isin) {
            continue;
        }
        if let Err(e) = record_ticker_isin(&mut *conn, ticker, isin, now).await {
            tracing::debug!("Could not record ISIN {isin} for {ticker}: {e}");
        }
    }
}

/// Gives each line that has no ISIN its own ticker when that ticker already has the shape of a
/// non-crypto ISIN, or the ISIN security_profile records for its ticker (#703), matching the V156
/// backfill so a line built from manual trades is priced by ISIN like a synced one. `account_id`
/// narrows it to one account; `None` covers every live manual account. Crypto accounts and Trade
/// Republic's `XF000...` crypto pseudo-ISINs are never linked.
pub async fn link_known_isins<'e>(db: impl DbExec<'e>, account_id: Option<i64>) -> db::Result<u64> {
    let scope = match account_id {
        Some(_) => "a.id = ?2",
        None => "a.is_manual = true AND a.deleted_at IS NULL",
    };
    let ticker_is_isin = "length(UPPER(TRIM(account_holding.ticker))) = 12 \
         AND UPPER(TRIM(account_holding.ticker)) GLOB '[A-Z][A-Z][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][0-9]' \
         AND UPPER(TRIM(account_holding.ticker)) NOT LIKE 'XF000%'";
    let sql = format!(
        "UPDATE account_holding SET isin = CASE \
         WHEN ({ticker_is_isin}) THEN UPPER(TRIM(account_holding.ticker)) \
         ELSE (SELECT p.isin FROM security_profile p \
         WHERE p.ticker = UPPER(TRIM(account_holding.ticker)) AND p.isin IS NOT NULL \
         AND p.isin NOT LIKE 'XF000%') END \
         WHERE isin IS NULL \
         AND EXISTS (SELECT 1 FROM account a WHERE a.id = account_holding.account_id \
         AND a.type <> ?1 AND {scope}) \
         AND (({ticker_is_isin}) \
         OR EXISTS (SELECT 1 FROM security_profile p \
         WHERE p.ticker = UPPER(TRIM(account_holding.ticker)) AND p.isin IS NOT NULL \
         AND p.isin NOT LIKE 'XF000%'))"
    );
    // allowed(any-member): the start-up job covers every member, and the other callers hold the
    // account
    let query = db::query(&sql).bind(AccountType::Crypto);
    let query = match account_id {
        Some(id) => query.bind(id),
        None => query,
    };
    query.execute(db).await
}

pub async fn insert<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    holding: &HoldingDraft,
    now: DateTime<Utc>,
) -> db::Result<AccountHolding> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    db::query_as(&format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, current_price, \
         quote_currency, provider_value_eur, provider_price_date, provider_pnl_eur, last_synced_at, \
         provider_wealth_tier, isin, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, \
         ?13, ?14, ?14) RETURNING {HOLDING_RETURNING}"
    ))
    .bind(account_id)
    .bind(&holding.ticker)
    .bind(&holding.name)
    .bind(holding.quantity)
    .bind(holding.average_buy_in)
    .bind(holding.current_price)
    .bind(&holding.quote_currency)
    .bind(holding.provider_value_eur)
    .bind(holding.provider_price_date)
    .bind(holding.provider_pnl_eur)
    .bind(holding.last_synced_at)
    .bind(holding.provider_wealth_tier)
    .bind(&holding.isin)
    .bind(now)
    .fetch_one(db)
    .await
}

/// Writes every column of the draft over the holding id.
pub async fn update<'e>(
    db: impl DbExec<'e>,
    id: i64,
    holding: &HoldingDraft,
    now: DateTime<Utc>,
) -> db::Result<AccountHolding> {
    // allowed(any-member): the callers pass accounts they checked for their member, or serve everyone
    db::query_as(&format!(
        "UPDATE account_holding SET ticker = ?2, name = ?3, quantity = ?4, average_buy_in = ?5, \
         current_price = ?6, quote_currency = ?7, provider_value_eur = ?8, provider_price_date = ?9, \
         provider_pnl_eur = ?10, last_synced_at = ?11, provider_wealth_tier = ?12, isin = ?13, updated_at = ?14 \
         WHERE id = ?1 RETURNING {HOLDING_RETURNING}"
    ))
    .bind(id)
    .bind(&holding.ticker)
    .bind(&holding.name)
    .bind(holding.quantity)
    .bind(holding.average_buy_in)
    .bind(holding.current_price)
    .bind(&holding.quote_currency)
    .bind(holding.provider_value_eur)
    .bind(holding.provider_price_date)
    .bind(holding.provider_pnl_eur)
    .bind(holding.last_synced_at)
    .bind(holding.provider_wealth_tier)
    .bind(&holding.isin)
    .bind(now)
    .fetch_one(db)
    .await
}

pub async fn delete_by_account<'e>(db: impl DbExec<'e>, account_id: i64) -> db::Result<u64> {
    // The callers pass accounts they checked for their member, or serve everyone.
    db::query(db::sql_any_member!(
        "DELETE FROM account_holding WHERE account_id = ?1"
    ))
    .bind(account_id)
    .execute(db)
    .await
}

pub async fn delete_by_account_except<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    keep_tickers: &[String],
) -> db::Result<u64> {
    // The callers pass accounts they checked for their member, or serve everyone.
    db::query(db::sql_any_member!(
        "DELETE FROM account_holding WHERE account_id = ?1 AND NOT (ticker IN (SELECT value FROM json_each(?2)))"
    ))
    .bind(account_id)
    .bind(keep_tickers)
    .execute(db)
    .await
}

pub async fn delete_by_accounts_and_tickers<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
    tickers: &[String],
) -> db::Result<u64> {
    // The callers pass accounts they checked for their member, or serve everyone.
    db::query(db::sql_any_member!(
        "DELETE FROM account_holding WHERE account_id IN (SELECT value FROM json_each(?1)) AND ticker IN (SELECT value FROM json_each(?2))"
    ))
    .bind(account_ids)
    .bind(tickers)
    .execute(db)
    .await
}

/// Replaces the account's holdings wholesale (delete, then insert each), the sidecar syncs' write.
pub async fn replace_all(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    holdings: &[HoldingDraft],
    now: DateTime<Utc>,
) -> db::Result<Vec<AccountHolding>> {
    delete_by_account(&mut *conn, account_id).await?;
    let mut saved = Vec::with_capacity(holdings.len());
    for holding in holdings {
        saved.push(insert(&mut *conn, account_id, holding, now).await?);
    }
    Ok(saved)
}

/// AccountService.upsertHolding: updates quantity and price of the ticker's holding on the
/// member's account and keeps its cost basis, or creates it with the price as its baseline cost
/// (no P&L at first sync). 404 when the member does not own the account.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument for each column it writes"
)]
pub async fn upsert_holding(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    member_id: i64,
    ticker: &str,
    name: Option<&str>,
    quantity: Decimal,
    current_price_eur: Option<Decimal>,
    now: DateTime<Utc>,
) -> AppResult<AccountHolding> {
    accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    if let Some(existing) = find_by_account_and_ticker(&mut *conn, account_id, ticker).await? {
        let mut draft = HoldingDraft::from(&existing);
        draft.quantity = quantity;
        draft.current_price = current_price_eur;
        draft.last_synced_at = Some(now);
        return Ok(update(&mut *conn, existing.id, &draft, now).await?);
    }
    let draft = HoldingDraft {
        ticker: ticker.to_owned(),
        name: name.map(str::to_owned),
        quantity,
        average_buy_in: current_price_eur,
        current_price: current_price_eur,
        last_synced_at: Some(now),
        ..HoldingDraft::default()
    };
    Ok(insert(&mut *conn, account_id, &draft, now).await?)
}

/// AccountService.pruneHoldings: drops the holdings whose ticker the latest sync no longer
/// reports as held; an empty keep set clears them all.
pub async fn prune_holdings<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    keep_tickers: &[String],
) -> db::Result<u64> {
    if keep_tickers.is_empty() {
        delete_by_account(db, account_id).await
    } else {
        delete_by_account_except(db, account_id, keep_tickers).await
    }
}
