//! The past daily value of the TR securities and PEA accounts, drawn from the trades of the
//! imported export. The legs stay DEPOSIT/WITHDRAWAL in the ledger (budget and cashflow read
//! them so) and are replayed as BUY/SELL in memory only.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::sync::PROVIDER;
use crate::AppState;
use crate::db::AsDbHandle;
use crate::error::AppResult;
use crate::ledger::instrument::is_isin;
use crate::ledger::model::{Account, AccountHolding, AccountType, Transaction, TransactionType};
use crate::ledger::{accounts, holdings, members, prices, reconstruct, transactions};

/// Backfills the traded instruments' prices and fills the holes of each account's history. Run
/// after the import committed, outside any transaction; never fatal.
pub(super) async fn draw(state: &AppState, member_id: i64) {
    let list = match accounts::find_all_by_member(&state.db, member_id).await {
        Ok(list) => list,
        Err(_) => {
            tracing::warn!("Trade Republic history not drawn (member={member_id})");
            return;
        }
    };
    for account in list.iter().filter(|a| {
        a.provider.as_deref() == Some(PROVIDER)
            && !a.is_kept_by_hand()
            && matches!(a.account_type, AccountType::Pea | AccountType::CompteTitres)
    }) {
        // The error is not printed: it could quote a row or an instrument.
        if draw_account(state, account).await.is_err() {
            tracing::warn!(
                "Trade Republic history not drawn (member={member_id}; account={})",
                account.id
            );
        }
    }
}

fn trade_type(tx: &Transaction) -> Option<TransactionType> {
    if !tx.external_id.as_deref()?.ends_with("_inv") {
        return None;
    }
    match tx.kind.as_deref()?.to_uppercase().as_str() {
        "BUY" => Some(TransactionType::Buy),
        "SELL" => Some(TransactionType::Sell),
        _ => None,
    }
}

async fn draw_account(state: &AppState, account: &Account) -> AppResult<()> {
    let ledger = transactions::find_synced_by_account(&state.db, account.id, None).await?;
    let mut trades: Vec<Transaction> = Vec::new();
    for mut tx in ledger {
        let Some(tx_type) = trade_type(&tx) else {
            continue;
        };
        // A partial ledger draws wrong days.
        if tx.ticker.is_none() || tx.quantity.is_none() {
            tracing::info!(
                "Trade Republic history not drawn: a trade lacks its details (account={})",
                account.id
            );
            return Ok(());
        }
        tx.tx_type = Some(tx_type);
        trades.push(tx);
    }
    if trades.is_empty() {
        return Ok(());
    }
    let held = holdings::find_by_account(&state.db, account.id).await?;
    let isins = isins_of(state, &trades, &held).await?;
    use_one_ticker(&mut trades, &held, &isins);
    backfill(state, account.member_id, &trades, &isins).await?;
    // A drawn day is never redrawn: anything that would draw it wrong stops here.
    if shares_differ(&trades, &held) {
        tracing::warn!(
            "Trade Republic history not drawn: the traded shares are not the held ones, a split is one cause (account={})",
            account.id
        );
        return Ok(());
    }
    if !all_priced(state, account.member_id, &trades, &isins).await? {
        tracing::warn!(
            "Trade Republic history not drawn: an instrument has no price (account={})",
            account.id
        );
        return Ok(());
    }
    // The holdings describe the last sync: the replay is anchored there.
    let zone = state.clock.zone();
    let as_of = account.last_synced_at.map_or_else(
        || state.clock.today(),
        |synced| synced.with_timezone(&zone).date_naive(),
    );
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx.as_handle(), account.member_id).await?;
    reconstruct::reconstruct_trades(
        &mut tx.as_handle(),
        account,
        &trades,
        &isins,
        as_of,
        state.clock.now(),
        zone,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The ISIN of each traded ticker, upper-cased: the holding's, else the recorded identity.
async fn isins_of(
    state: &AppState,
    trades: &[Transaction],
    held: &[AccountHolding],
) -> sqlx::Result<HashMap<String, String>> {
    let mut isins = HashMap::new();
    for ticker in trades.iter().filter_map(|t| t.ticker.as_deref()) {
        let upper = ticker.to_uppercase();
        if isins.contains_key(&upper) {
            continue;
        }
        let isin = if is_isin(&upper) {
            Some(upper.clone())
        } else if let Some(isin) = held
            .iter()
            .filter(|h| h.ticker.eq_ignore_ascii_case(ticker))
            .find_map(|h| h.isin.clone())
        {
            Some(isin)
        } else {
            crate::db::query_scalar(crate::db::sql!(
                "SELECT isin FROM security_profile WHERE upper(ticker) = $1 AND isin IS NOT NULL"
            ))
            .bind(&upper)
            .fetch_optional(&state.db)
            .await?
        };
        if let Some(isin) = isin {
            isins.insert(upper, isin.to_uppercase());
        }
    }
    Ok(isins)
}

/// Trades of one ISIN booked under several tickers (its bare ISIN while the resolver was
/// unavailable, or an older answer) take the ticker the holding, or else another trade, has.
fn use_one_ticker(
    trades: &mut [Transaction],
    held: &[AccountHolding],
    isins: &HashMap<String, String>,
) {
    let mut tickers: HashMap<String, String> = HashMap::new();
    let traded = trades.iter().filter_map(|t| t.ticker.as_ref());
    for ticker in traded {
        if let Some(isin) = isins.get(&ticker.to_uppercase())
            && !isin.eq_ignore_ascii_case(ticker)
        {
            tickers.insert(isin.clone(), ticker.clone());
        }
    }
    for holding in held {
        if let Some(isin) = &holding.isin {
            tickers.insert(isin.to_uppercase(), holding.ticker.clone());
        }
    }
    for trade in trades {
        if let Some(ticker) = trade.ticker.as_ref()
            && let Some(other) = isins
                .get(&ticker.to_uppercase())
                .and_then(|isin| tickers.get(isin))
        {
            trade.ticker = Some(other.clone());
        }
    }
}

/// Daily prices of every traded instrument from its first trade, sold-out lines included, under
/// its ticker, its ISIN and the instrument a price alias makes it follow.
async fn backfill(
    state: &AppState,
    member_id: i64,
    trades: &[Transaction],
    isins: &HashMap<String, String>,
) -> AppResult<()> {
    let aliases =
        crate::accounts::price_alias::aliases_of(&mut state.db.pool_handle(), member_id).await?;
    let mut first: BTreeMap<String, NaiveDate> = BTreeMap::new();
    for trade in trades {
        let Some(ticker) = trade.ticker.as_deref().map(str::to_uppercase) else {
            continue;
        };
        for key in [isins.get(&ticker), aliases.get(&ticker), Some(&ticker)]
            .into_iter()
            .flatten()
        {
            let day = first.entry(key.clone()).or_insert(trade.date);
            *day = (*day).min(trade.date);
        }
    }
    // One backfill per first day, so a later instrument is not asked again on every sync.
    let mut by_start: BTreeMap<NaiveDate, BTreeSet<String>> = BTreeMap::new();
    for (key, day) in first {
        by_start.entry(day).or_default().insert(key);
    }
    for (from, keys) in by_start {
        if state
            .connectors
            .seams
            .price_backfill
            .backfill(&keys, from)
            .await
            .is_err()
        {
            tracing::warn!("Trade Republic price backfill failed; the history will be shorter");
        }
    }
    Ok(())
}

/// Whether every traded instrument has a stored price, under its ticker, its ISIN or the
/// instrument it follows. The replay values a held line without any at today's figure.
async fn all_priced(
    state: &AppState,
    member_id: i64,
    trades: &[Transaction],
    isins: &HashMap<String, String>,
) -> AppResult<bool> {
    let aliases =
        crate::accounts::price_alias::aliases_of(&mut state.db.pool_handle(), member_id).await?;
    let traded: BTreeSet<String> = trades
        .iter()
        .filter_map(|t| t.ticker.as_deref().map(str::to_uppercase))
        .collect();
    let keys_of = |ticker: &String| {
        [Some(ticker), isins.get(ticker), aliases.get(ticker)]
            .into_iter()
            .flatten()
            .cloned()
            .collect::<Vec<String>>()
    };
    let keys: Vec<String> = traded.iter().flat_map(keys_of).collect();
    let priced: BTreeSet<String> = prices::priced_tickers(&state.db, &keys)
        .await?
        .into_iter()
        .collect();
    Ok(traded
        .iter()
        .all(|ticker| keys_of(ticker).iter().any(|key| priced.contains(key))))
}

/// Whether some line's trades do not add up to the shares held, beyond 1% of what was bought:
/// room for rounding, not for a missing trade or a split.
fn shares_differ(trades: &[Transaction], held: &[AccountHolding]) -> bool {
    // Per ticker: the shares bought, and those the trades leave unexplained.
    let mut lines: HashMap<String, (Decimal, Decimal)> = HashMap::new();
    for trade in trades {
        if let (Some(ticker), Some(quantity)) = (&trade.ticker, trade.quantity) {
            let line = lines.entry(ticker.to_uppercase()).or_default();
            if trade.tx_type == Some(TransactionType::Buy) {
                line.0 += quantity.abs();
                line.1 += quantity.abs();
            } else {
                line.1 -= quantity.abs();
            }
        }
    }
    for holding in held {
        lines.entry(holding.ticker.to_uppercase()).or_default().1 -= holding.quantity;
    }
    lines
        .values()
        .any(|(bought, left)| left.abs() * Decimal::ONE_HUNDRED > *bought)
}
