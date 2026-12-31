//! HoldingComputeService: the positions of a manual investment account, rebuilt from its BUY and
//! SELL rows and the crypto sent to another wallet (net quantity, and a fee-inclusive volume-weighted buy-in, the French PMP).

use std::collections::{BTreeMap, HashMap};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::decimal::{HALF_UP, divide};
use super::holdings;
use super::model::{
    AccountHolding, HoldingDraft, KIND_ONCHAIN_IN, KIND_ONCHAIN_OUT, KIND_REWARD, Transaction,
    TransactionType,
};
use super::transactions;

/// The `kind` of a WITHDRAWAL row whose crypto left for another wallet: it reduces the position
/// without being a sale. A WITHDRAWAL without it is money, and moves no position.
pub const KIND_CRYPTO_WITHDRAWAL: &str = "CRYPTO_WITHDRAWAL";

pub fn is_crypto_withdrawal(tx: &Transaction) -> bool {
    tx.tx_type == Some(TransactionType::Withdrawal)
        && tx.kind.as_deref() == Some(KIND_CRYPTO_WITHDRAWAL)
}

/// What a Trade Republic investment leg is: the ledger keeps it as a DEPOSIT or a WITHDRAWAL (budget
/// and cashflow read it so), and only its kind says it is a trade.
pub fn transfer_leg_trade(tx: &Transaction) -> Option<TransactionType> {
    if !tx.external_id.as_deref()?.ends_with("_inv") {
        return None;
    }
    match tx.kind.as_deref()?.to_uppercase().as_str() {
        "BUY" => Some(TransactionType::Buy),
        "SELL" => Some(TransactionType::Sell),
        _ => None,
    }
}

/// The coins a wallet's row brought in, or took out as a negative quantity; None for any other row.
pub fn on_chain_quantity(tx: &Transaction) -> Option<Decimal> {
    if tx.tx_type.is_some() {
        return None;
    }
    let quantity = tx.quantity.unwrap_or_default().abs();
    match tx.kind.as_deref() {
        Some(KIND_ONCHAIN_IN | KIND_REWARD) => Some(quantity),
        Some(KIND_ONCHAIN_OUT) => Some(-quantity),
        // A Bitcoin wallet's rows carry no kind: the amount has the sign.
        None if tx.external_id.as_deref()?.starts_with("btc_") => {
            Some(if tx.amount.is_sign_negative() {
                -quantity
            } else {
                quantity
            })
        }
        _ => None,
    }
}

/// The average cost of the coins a wallet holds, by ticker: each receipt at its day's price, what is
/// sent taking its share of the cost with it. A coin is left out when its receipts do not bring in
/// all that is held, within 1%. `ledger` is one account's rows, oldest first, `held` its lines.
pub fn received_average(
    ledger: &[Transaction],
    held: &[AccountHolding],
) -> HashMap<String, Decimal> {
    let mut moves: Vec<(&Transaction, Decimal)> = ledger
        .iter()
        .filter_map(|tx| Some((tx, on_chain_quantity(tx)?)))
        .collect();
    // Receipts first within a day: sending what came in that day is no shortfall.
    moves.sort_by_key(|(tx, quantity)| (tx.date, quantity.is_sign_negative()));
    // Coins held, their cost, and whether each receipt had a price.
    let mut pools: HashMap<String, (Decimal, Decimal, bool)> = HashMap::new();
    for (tx, quantity) in moves {
        let Some(ticker) = tx.ticker.as_deref() else {
            continue;
        };
        let (coins, cost, priced) =
            pools
                .entry(ticker.to_uppercase())
                .or_insert((Decimal::ZERO, Decimal::ZERO, true));
        if quantity > Decimal::ZERO {
            // Emptied, then filled again: what the coins gone had cost is no part of these.
            if coins.is_zero() {
                (*cost, *priced) = (Decimal::ZERO, true);
            }
            *priced &= tx.price_per_unit.is_some();
            *coins += quantity;
            *cost += quantity * tx.price_per_unit.unwrap_or_default();
        } else if -quantity >= *coins {
            (*coins, *cost) = (Decimal::ZERO, Decimal::ZERO);
        } else {
            *cost -= divide(*cost * -quantity, *coins, 8, HALF_UP);
            *coins += quantity;
        }
    }
    held.iter()
        .filter_map(|h| {
            let (coins, cost, priced) = pools.get(&h.ticker.to_uppercase())?;
            let missing = (h.quantity - coins) * Decimal::ONE_HUNDRED;
            (*priced && *coins > Decimal::ZERO && missing <= h.quantity)
                .then(|| (h.ticker.clone(), divide(*cost, *coins, 8, HALF_UP)))
        })
        .collect()
}

/// The rows that move a position, oldest first: purchases, sales and crypto withdrawals.
pub async fn position_rows<'e>(
    db: impl crate::db::DbExec<'e>,
    account_id: i64,
) -> crate::db::Result<Vec<Transaction>> {
    let mut rows = transactions::find_by_account_and_tx_types(
        db,
        account_id,
        &[
            TransactionType::Buy,
            TransactionType::Sell,
            TransactionType::Withdrawal,
        ],
    )
    .await?;
    rows.retain(|tx| tx.tx_type != Some(TransactionType::Withdrawal) || is_crypto_withdrawal(tx));
    Ok(rows)
}

/// One ticker's position as the trades add up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetPosition {
    /// BUY quantities minus SELL and withdrawn quantities; zero or less means the position is closed.
    pub quantity: Decimal,
    /// Σ(qty × price + fees) / Σ(qty) over the BUY rows since the line was last sold out, at scale
    /// 8, None without any BUY.
    pub average_buy_in: Option<Decimal>,
    /// The name of the newest trade carrying one.
    pub name: Option<String>,
}

#[derive(Default)]
struct Accumulator {
    quantity: Decimal,
    numerator: Decimal,
    denominator: Decimal,
    traded: bool,
    name: Option<String>,
}

/// Folds trades, oldest first, into one position per ticker. A row without a ticker is skipped;
/// one without a quantity only contributes its name. A missing price or fee counts as zero.
pub fn net_positions(trades: &[Transaction]) -> BTreeMap<String, NetPosition> {
    let mut by_ticker: HashMap<&str, Accumulator> = HashMap::new();
    for tx in trades {
        let Some(ticker) = tx
            .ticker
            .as_deref()
            .filter(|t| !crate::ledger::sync_values::java_is_blank(t))
        else {
            continue;
        };
        let acc = by_ticker.entry(ticker).or_default();
        if tx.name.is_some() {
            acc.name.clone_from(&tx.name);
        }
        let Some(qty) = tx.quantity else {
            continue;
        };
        acc.traded = true;
        if tx.tx_type == Some(TransactionType::Buy) {
            // Sold out, then bought again: what the shares gone had cost is no part of these.
            if acc.quantity.is_zero() {
                acc.numerator = Decimal::ZERO;
                acc.denominator = Decimal::ZERO;
            }
            acc.quantity += qty;
            let price = tx.price_per_unit.unwrap_or(Decimal::ZERO);
            let fees = tx.fees.unwrap_or(Decimal::ZERO).abs();
            acc.numerator += qty * price + fees;
            acc.denominator += qty;
        } else {
            acc.quantity -= qty;
        }
    }
    by_ticker
        .into_iter()
        // A ticker seen only on quantity-less rows never entered Java's quantity map.
        .filter(|(_, acc)| acc.traded)
        .map(|(ticker, acc)| {
            let average_buy_in = (acc.denominator > Decimal::ZERO)
                .then(|| divide(acc.numerator, acc.denominator, 8, HALF_UP));
            (
                ticker.to_owned(),
                NetPosition {
                    quantity: acc.quantity,
                    average_buy_in,
                    name: acc.name,
                },
            )
        })
        .collect()
}

/// One line's shares as its trades add up, for [`held_since`].
#[derive(Default)]
struct Run {
    shares: Decimal,
    bought: Decimal,
    since: Option<NaiveDate>,
    /// Shares left that no purchase brought in, or a trade gives no quantity: some are missing.
    incomplete: bool,
    /// The day being read, the shares held when it began and those sold in it.
    day: NaiveDate,
    opening: Decimal,
    sold: Decimal,
}

/// The day each held line was first bought, by its ticker, counted again from the next purchase
/// once it was sold out. A line is left out when its trades do not add up to the shares held,
/// beyond 1% (a purchase never imported, shares transferred in, a split): its first known purchase
/// may not be its first. `ledger` is one account's rows, `held` its lines.
pub fn held_since(ledger: &[Transaction], held: &[AccountHolding]) -> HashMap<String, NaiveDate> {
    // A trade names its line by its ticker, or by its ISIN while no ticker was known for it.
    let mut lines: HashMap<String, &str> = HashMap::new();
    for isin_first in [true, false] {
        for h in held {
            let key = if isin_first {
                h.isin.as_deref()
            } else {
                Some(h.ticker.as_str())
            };
            if let Some(key) = key {
                lines.insert(key.to_uppercase(), &h.ticker);
            }
        }
    }
    let mut trades: Vec<(NaiveDate, bool, &str, Option<Decimal>)> = ledger
        .iter()
        .filter_map(|tx| {
            let line = lines.get(&tx.ticker.as_deref()?.to_uppercase())?;
            let sells = match transfer_leg_trade(tx).or(tx.tx_type)? {
                TransactionType::Buy => false,
                TransactionType::Sell => true,
                _ if is_crypto_withdrawal(tx) => true,
                _ => return None,
            };
            Some((tx.date, sells, *line, tx.quantity.map(|q| q.abs())))
        })
        .collect();
    // Purchases first within a day: selling what was bought that day is no shortfall.
    trades.sort_by_key(|&(date, sells, ..)| (date, sells));

    let mut runs: HashMap<&str, Run> = HashMap::new();
    for (date, sells, line, quantity) in trades {
        let run = runs.entry(line).or_default();
        let Some(quantity) = quantity else {
            run.incomplete = true;
            continue;
        };
        if run.day != date {
            run.day = date;
            run.opening = run.shares;
            run.sold = Decimal::ZERO;
        }
        if !sells {
            if run.shares <= Decimal::ZERO {
                run.since = Some(date);
            }
            run.shares += quantity;
            run.bought += quantity;
            continue;
        }
        run.shares -= quantity;
        if run.shares < Decimal::ZERO {
            run.incomplete |= run.shares.abs() * Decimal::ONE_HUNDRED > run.bought;
            run.shares = Decimal::ZERO;
        }
        // Every share the day began with is gone: those left were bought that day.
        run.sold += quantity;
        if run.opening > Decimal::ZERO && run.sold >= run.opening {
            run.since = Some(date);
        }
    }
    held.iter()
        .filter_map(|h| {
            let run = runs.get(h.ticker.as_str())?;
            let gap = (run.shares - h.quantity).abs() * Decimal::ONE_HUNDRED;
            (!run.incomplete && h.quantity > Decimal::ZERO && gap <= h.quantity)
                .then(|| Some((h.ticker.clone(), run.since?)))
                .flatten()
        })
        .collect()
}

async fn delete_holding<'e>(db: impl crate::db::DbExec<'e>, id: i64) -> crate::db::Result<()> {
    // The id was read among the holdings of the account being recomputed.
    crate::db::query(crate::db::sql_any_member!(
        "DELETE FROM account_holding WHERE id = ?1"
    ))
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// HoldingComputeService.recomputeHoldings: deletes the holdings of closed positions, updates
/// the open ones in place (keeping their other columns, and their name unless a trade carries
/// one) and creates the missing ones. Holdings of tickers no trade mentions are left alone. A
/// line without an ISIN then takes the one recorded for its ticker (#703).
pub async fn recompute_holdings(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    now: DateTime<Utc>,
) -> crate::db::Result<()> {
    let trades = position_rows(&mut *conn, account_id).await?;
    let positions = net_positions(&trades);
    let existing: HashMap<String, _> = holdings::find_by_account(&mut *conn, account_id)
        .await?
        .into_iter()
        .map(|h| (h.ticker.clone(), h))
        .collect();

    let mut to_save = Vec::new();
    for (ticker, position) in positions {
        let held = existing.get(&ticker);
        if position.quantity <= Decimal::ZERO {
            if let Some(holding) = held {
                delete_holding(&mut *conn, holding.id).await?;
            }
            continue;
        }
        let mut draft = held.map_or_else(
            || HoldingDraft {
                ticker: ticker.clone(),
                ..HoldingDraft::default()
            },
            HoldingDraft::from,
        );
        draft.quantity = position.quantity;
        draft.average_buy_in = position.average_buy_in;
        if position.name.is_some() {
            draft.name = position.name;
        }
        to_save.push((held.map(|h| h.id), draft));
    }
    for (id, draft) in to_save {
        match id {
            Some(id) => {
                holdings::update(&mut *conn, id, &draft, now).await?;
            }
            None => {
                holdings::insert(&mut *conn, account_id, &draft, now).await?;
            }
        }
    }
    holdings::link_known_isins(&mut *conn, Some(account_id)).await?;
    Ok(())
}
