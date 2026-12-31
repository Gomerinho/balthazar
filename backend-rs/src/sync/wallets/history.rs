//! What every on-chain history import writes: one ledger row per asset movement, and the past
//! days of the balance history they draw. A chain module hands over its complete movements; all
//! network calls (prices included) happen before the one write transaction opens.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::repo;
use super::rpc::{ErrorKind, WalletError};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::ledger::holding_compute::received_average;
use crate::ledger::model::{
    Account, HoldingDraft, KIND_ONCHAIN_IN, KIND_ONCHAIN_OUT, KIND_REWARD, NewTransaction,
    Transaction,
};
use crate::ledger::snapshots::{self, NewSnapshot};
use crate::ledger::{accounts, holdings, reconstruct, transactions};

/// How far the last close is carried over days without one.
const MAX_PRICE_GAP_DAYS: u64 = 7;
/// The scale of the `quantity` column.
pub const QUANTITY_SCALE: u32 = 8;

/// One asset moving in or out of the wallet as a whole.
pub struct Movement {
    pub external_id: String,
    pub date: NaiveDate,
    pub ticker: &'static str,
    /// Signed, in the asset.
    pub quantity: Decimal,
    /// The network fee the wallet paid, in the asset.
    pub fee: Option<Decimal>,
    pub network: &'static str,
    /// The movement is nothing but the fee.
    pub fee_only: bool,
    pub kind: Option<&'static str>,
}

pub fn kind_of(quantity: Decimal) -> &'static str {
    if quantity.is_sign_negative() {
        KIND_ONCHAIN_OUT
    } else {
        KIND_ONCHAIN_IN
    }
}

/// The signed quantity of a row an import stored with its [`kind_of`].
pub fn stored_quantity(row: &Transaction) -> Option<Decimal> {
    let quantity = row.quantity?.abs();
    match row.kind.as_deref()? {
        KIND_ONCHAIN_IN | KIND_REWARD => Some(quantity),
        KIND_ONCHAIN_OUT => Some(-quantity),
        _ => None,
    }
}

/// The wallet's account when an import may write on it: neither deleted nor kept by hand.
async fn writable_account(
    conn: &mut crate::db::DbHandle<'_>,
    wallet: &repo::Wallet,
    member_id: i64,
) -> AppResult<Option<Account>> {
    let external_id = super::service::external_id(wallet);
    Ok(
        accounts::find_by_external_id_and_member(conn, &external_id, member_id)
            .await?
            .filter(|a| a.deleted_at.is_none() && !a.is_kept_by_hand()),
    )
}

/// The wallet's address and the rows already on its account; None when nothing may be written.
pub async fn stored(
    state: &AppState,
    wallet_id: i64,
    member_id: i64,
) -> AppResult<Option<(String, Vec<Transaction>)>> {
    let mut conn = state.db.pool_handle();
    let Some(wallet) = repo::find_by_id_and_member(&state.db, wallet_id, member_id).await? else {
        return Ok(None);
    };
    let Some(account) = writable_account(&mut conn, &wallet, member_id).await? else {
        return Ok(None);
    };
    let rows = transactions::find_by_account_newest_first(&mut conn, account.id).await?;
    Ok(Some((wallet.address, rows)))
}

type Series = BTreeMap<NaiveDate, Decimal>;

/// Daily EUR closes of every asset that moved, from the first movement to today.
async fn series(
    state: &AppState,
    movements: &[Movement],
) -> Result<HashMap<&'static str, Series>, WalletError> {
    let Some(first) = movements.iter().map(|m| m.date).min() else {
        return Ok(HashMap::new());
    };
    // Starts early so the first day has a close to carry.
    let from = first - Days::new(MAX_PRICE_GAP_DAYS);
    let today = state.clock.today();
    let mut all = HashMap::new();
    for ticker in movements.iter().map(|m| m.ticker).collect::<BTreeSet<_>>() {
        // A euro stablecoin Yahoo has no series for.
        let series: Series = if ticker == "EURC" {
            from.iter_days()
                .take_while(|day| *day <= today)
                .map(|day| (day, Decimal::ONE))
                .collect()
        } else {
            daily_history(state, ticker, from, today)
                .await
                .into_iter()
                .collect()
        };
        // Writing the other assets alone would hide this one from the next import: movements that
        // cancel out leave no gap in the balances.
        if series.is_empty() {
            return Err(WalletError::new(
                ErrorKind::Price,
                format!("no price history for {ticker}"),
            ));
        }
        all.insert(ticker, series);
    }
    Ok(all)
}

/// Daily closes of a crypto asset in EUR within [from, to]. Empty when unknown.
async fn daily_history(
    state: &AppState,
    ticker: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<(NaiveDate, Decimal)> {
    // The bare ticker names a coin CoinGecko prices; Yahoo serves it as a currency pair.
    let pair = match ticker {
        // Unknown to Yahoo: CoinGecko, whose public API stops a year back.
        "MPS" | "PSOL" => {
            let coingecko = state.market.coingecko();
            return coingecko.historical_prices_eur(ticker, from, to).await;
        }
        // Unknown to Yahoo too, but a Swiss franc stablecoin.
        "ZCHF" => "CHFEUR=X".to_owned(),
        _ => format!("{ticker}-EUR"),
    };
    state
        .market
        .yahoo()
        .historical_prices_eur(&pair, from, to)
        .await
}

/// The day's close, or the latest one at most a week older.
fn price_on(series: Option<&Series>, day: NaiveDate) -> Option<Decimal> {
    series?
        .range(day - Days::new(MAX_PRICE_GAP_DAYS)..=day)
        .next_back()
        .map(|(_, price)| *price)
}

fn eur(quantity: Decimal, price: Decimal) -> AppResult<Decimal> {
    let value = quantity
        .checked_mul(price)
        .ok_or_else(|| AppError::internal("on-chain value out of range"))?;
    Ok(set_scale(value, 2, HALF_UP))
}

fn row(account_id: i64, movement: &Movement, price: Decimal) -> AppResult<NewTransaction> {
    let quantity = set_scale(movement.quantity.abs(), QUANTITY_SCALE, HALF_UP);
    let Movement {
        network, ticker, ..
    } = movement;
    let description = if movement.fee_only {
        format!("Frais de réseau {network} : {quantity} {ticker}")
    } else if movement.kind == Some(KIND_REWARD) {
        format!("Récompense de staking {network} : {quantity} {ticker}")
    } else {
        let verb = if movement.quantity > Decimal::ZERO {
            "reçu"
        } else {
            "envoyé"
        };
        format!("{network} {verb} : {quantity} {ticker}")
    };
    let mut row = NewTransaction::new(
        account_id,
        movement.date,
        description,
        eur(movement.quantity, price)?,
    );
    row.external_id = Some(movement.external_id.clone());
    // Moves no budget, and carries no trade type: a receipt is no proof of a purchase.
    row.budget_neutral = true;
    row.kind = movement.kind.map(str::to_owned);
    row.ticker = Some(movement.ticker.into());
    row.quantity = Some(quantity);
    row.price_per_unit = Some(price);
    row.fees = movement.fee.map(|fee| eur(fee, price)).transpose()?;
    Ok(row)
}

/// Puts right a row stored before its movement was read as it is now. What the member set stays.
async fn correct(
    conn: &mut crate::db::DbHandle<'_>,
    mut stored: Transaction,
    new: NewTransaction,
) -> AppResult<()> {
    if stored.quantity != new.quantity {
        stored.description = new.description;
        stored.amount = new.amount;
        stored.quantity = new.quantity;
        stored.price_per_unit = new.price_per_unit;
        stored.fees = new.fees;
    }
    stored.kind = new.kind;
    let category = stored.category_id;
    transactions::update_synced(conn, &stored, category).await?;
    Ok(())
}

/// Imports the rows not stored yet, corrects those that moved another amount and, when `draw` says the movements explain the whole wallet,
/// the past days up to yesterday. A day where a held asset has no price is not drawn.
pub async fn write(
    state: &AppState,
    wallet_id: i64,
    member_id: i64,
    mut movements: Vec<Movement>,
    draw: bool,
) -> Result<(), WalletError> {
    if movements.is_empty() {
        return Ok(());
    }
    movements.sort_by_key(|m| m.date);
    let series = series(state, &movements).await?;
    commit(state, wallet_id, member_id, &movements, &series, draw).await?;
    Ok(())
}

async fn commit(
    state: &AppState,
    wallet_id: i64,
    member_id: i64,
    movements: &[Movement],
    series: &HashMap<&'static str, Series>,
    draw: bool,
) -> AppResult<()> {
    let now = state.clock.now();
    let mut tx = state.db.begin().await?;
    let mut conn = tx.as_handle();
    let Some(wallet) = repo::find(&mut conn, wallet_id, member_id).await? else {
        return Ok(());
    };
    let Some(account) = writable_account(&mut conn, &wallet, member_id).await? else {
        return Ok(());
    };

    let mut stored: HashMap<String, Transaction> =
        transactions::find_by_account_newest_first(&mut conn, account.id)
            .await?
            .into_iter()
            .filter_map(|t| Some((t.external_id.clone()?, t)))
            .collect();
    let mut rows = Vec::new();
    for movement in movements {
        let known = stored.remove(&movement.external_id);
        if movement.quantity.is_zero() {
            // A dust movement is stored as zero, and stays.
            if let Some(known) = known.filter(|k| stored_quantity(k) != Some(Decimal::ZERO)) {
                transactions::delete(&mut conn, known.id).await?;
            }
            continue;
        }
        let quantity = set_scale(movement.quantity, QUANTITY_SCALE, HALF_UP);
        if known.as_ref().is_some_and(|known| {
            movement.kind.is_none() || stored_quantity(known) == Some(quantity)
        }) {
            continue;
        }
        let Some(price) = price_on(series.get(movement.ticker), movement.date) else {
            continue;
        };
        let new = row(account.id, movement, price)?;
        match known {
            Some(known) => correct(&mut conn, known, new).await?,
            None => rows.push(new),
        }
    }
    transactions::insert_batch(&mut conn, &rows, now).await?;
    cost_from_receipts(&mut conn, account.id, now).await?;

    if draw {
        draw_days(state, &mut conn, account.id, movements, series).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Gives each coin the average cost its receipts prove, in place of its price on the day the wallet
/// was added, or of one typed by hand.
async fn cost_from_receipts(
    conn: &mut crate::db::DbHandle<'_>,
    account_id: i64,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let ledger = transactions::find_security_moves(&mut *conn, &[account_id]).await?;
    let held = holdings::find_by_account(&mut *conn, account_id).await?;
    let averages = received_average(&ledger, &held);
    for line in &held {
        let average = averages.get(&line.ticker).copied();
        if average.is_some() && average != line.average_buy_in {
            let mut draft = HoldingDraft::from(line);
            draft.average_buy_in = average;
            holdings::update(&mut *conn, line.id, &draft, now).await?;
        }
    }
    Ok(())
}

/// `movements` are in date order.
async fn draw_days(
    state: &AppState,
    conn: &mut crate::db::DbHandle<'_>,
    account_id: i64,
    movements: &[Movement],
    series: &HashMap<&'static str, Series>,
) -> AppResult<()> {
    let now = state.clock.now();
    let today = state.clock.today();
    let zone = state.clock.zone();
    // Below this a holding is what rounding stored quantities leaves, and needs no price.
    let dust = Decimal::new(1, 7);
    let mut days = Vec::new();
    let mut held: BTreeMap<&str, Decimal> = BTreeMap::new();
    let mut pending = movements.iter().peekable();
    let mut day = movements.first().map_or(today, |m| m.date);
    let first = day;
    while day < today {
        while let Some(movement) = pending.next_if(|m| m.date <= day) {
            *held.entry(movement.ticker).or_default() += movement.quantity;
        }
        let mut balance = Decimal::ZERO;
        let mut unpriced = false;
        for (ticker, quantity) in held.iter().filter(|(_, q)| **q > Decimal::ZERO) {
            match price_on(series.get(*ticker), day) {
                Some(price) => balance += eur(*quantity, price)?,
                None => unpriced |= *quantity > dust,
            }
        }
        if !unpriced && series.values().any(|s| price_on(Some(s), day).is_some()) {
            // No gain is claimed on past days: the cost of the coins held that day is not worked
            // out, and the accounts' period gain does not read it.
            days.push(NewSnapshot::derived(account_id, day, balance, balance));
        }
        day = day + Days::new(1);
    }
    let stored: HashMap<NaiveDate, _> =
        snapshots::find_by_account_between(&mut *conn, account_id, first, today - Days::new(1))
            .await?
            .into_iter()
            .map(|s| (s.date, s))
            .collect();
    for snapshot in &days {
        let changed = stored.get(&snapshot.date).is_some_and(|row| {
            reconstruct::is_drawn(row, zone)
                && (row.balance != snapshot.balance
                    || row.invested_amount != snapshot.invested_amount)
        });
        if changed {
            snapshots::update_derived_amounts(
                &mut *conn,
                account_id,
                snapshot.date,
                snapshot.balance,
                snapshot.invested_amount,
            )
            .await?;
        }
    }
    days.retain(|s| !stored.contains_key(&s.date));
    snapshots::insert_if_absent_batch(conn, &days, now).await?;
    Ok(())
}
