//! HoldingComputeService: the positions of a manual investment account, rebuilt from its BUY and
//! SELL rows and the crypto sent to another wallet (net quantity, and a fee-inclusive volume-weighted buy-in, the French PMP).

use std::collections::{BTreeMap, HashMap};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::decimal::{HALF_UP, divide};
use super::holdings;
use super::model::{AccountHolding, HoldingDraft, Transaction, TransactionType};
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
            let fees = tx.fees.unwrap_or(Decimal::ZERO);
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
    crate::db::query(crate::db::sql!("DELETE FROM account_holding WHERE id = ?1"))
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
        let mut draft = held
            .map(HoldingDraft::from)
            .unwrap_or_else(|| HoldingDraft {
                ticker: ticker.clone(),
                ..HoldingDraft::default()
            });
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
