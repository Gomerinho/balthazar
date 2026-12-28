//! The basis of the prices a closed holding is valued with (docs/features/fortuneo.md, "Balance-
//! history reconstruction"). The price source adjusts its past prices for later splits, reverse
//! splits and rights issues, and does not list all of them, while a ledger keeps the shares and
//! the prices as they were traded. The price paid for a line on a day says which basis the stored
//! price of that day is on: nothing else has to be known. Nothing here reads or writes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::model::{Transaction, TransactionType};

/// A stored price within this factor of the price paid that day is the same price: the close
/// against an order of the day.
const SAME: Decimal = Decimal::from_parts(125, 0, 0, false, 2);
/// Orders agree when each ratio is within this factor of their median: one made on a rough day
/// may stand out.
const AGREE: Decimal = Decimal::from_parts(15, 0, 0, false, 1);
/// Around a median that says "same price", an order further than this is no rough day: the basis
/// changed while the line was held.
const BREAK: Decimal = Decimal::from_parts(18, 0, 0, false, 1);

/// What the orders of a closed holding say of the stored prices of its days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Every stored price is this many times the price the line traded at.
    Ratio(Decimal),
    /// The orders contradict each other: the days cannot be valued.
    Unknown,
}

/// The days of one line, from `from` to the day before `until`, whose stored prices are not on
/// the basis of its trades.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub ticker: String,
    pub from: NaiveDate,
    pub until: NaiveDate,
    pub basis: Basis,
}

/// The closed holdings of `trades` (in date order, as the replay applies them) whose stored
/// prices are not those the line traded at.
///
/// A holding is closed when its shares are back to zero, or on a day of `breaks`: a split
/// replayed under the line's own ticker, after which the shares are no longer those of before.
/// The orders of that day are of the shares of before, as the replay applies them. The holding
/// still open at the end is never judged: what is held is valued at today's prices.
///
/// Each purchase or sale in euros with a unit price and a stored price of its day gives one
/// ratio, stored over paid. With one order, only a ratio beyond [`AGREE`] counts: no session moves
/// a price that far. With several, they must agree around their median (the mean of the two in
/// the middle for an even count); a median within [`SAME`] changes nothing. The holding a split
/// ends without an order to go by takes the ratio of the split, its shares before over its
/// shares after, times the ratio of the holding the split begins: the source restates the prices of
/// before by both. Left out like that one when its orders contradict each other. The other holdings
/// of the line are not asked: each is judged on its own orders.
pub fn of_closed_holdings(
    trades: &[&Transaction],
    prices: &HashMap<(String, NaiveDate), Decimal>,
    breaks: &BTreeSet<(String, NaiveDate)>,
) -> Vec<Period> {
    let mut by_line: BTreeMap<&str, BTreeMap<NaiveDate, Vec<&Transaction>>> = BTreeMap::new();
    for tx in trades {
        if let Some(ticker) = tx.ticker.as_deref().filter(|_| tx.quantity.is_some()) {
            let days = by_line.entry(ticker).or_default();
            days.entry(tx.date).or_default().push(tx);
        }
    }
    let mut periods = Vec::new();
    for (ticker, days) in by_line {
        let mut position = Decimal::ZERO;
        // The first day of the holding, and the ratios of its orders so far, in their order.
        let mut open: Option<(NaiveDate, Vec<Decimal>)> = None;
        // The holdings a split ended without an order to go by, each with the ratio of its split:
        // they wait for the basis of the holding after.
        let mut waiting: Vec<(NaiveDate, NaiveDate, Decimal)> = Vec::new();
        let mut close = |from: NaiveDate, until: NaiveDate, basis: Option<Basis>| {
            if let Some(basis) = basis.filter(|_| from < until) {
                periods.push(Period {
                    ticker: ticker.to_owned(),
                    from,
                    until,
                    basis,
                });
            }
        };
        for (day, orders) in days {
            let broken = breaks.contains(&(ticker.to_owned(), day));
            let mut ratios = Vec::new();
            // The shares before and after the split of the day: it comes after the orders.
            let mut split = None;
            for tx in orders {
                let Some(moved) = tx.quantity.map(|q| q.abs()) else {
                    continue;
                };
                let bought = tx.tx_type == Some(TransactionType::Buy);
                let next = position.saturating_add(if bought { moved } else { -moved });
                if broken && tx.price_per_unit.is_none() {
                    split = Some((position, next));
                }
                position = next;
                ratios.extend(ratio(tx, prices));
            }
            match open.as_mut() {
                Some((_, known)) => known.extend(ratios),
                None if position > Decimal::ZERO => open = Some((day, ratios)),
                None => {}
            }
            if let Some((before, after)) = split
                && let Some((from, ratios)) = open.take()
            {
                match before.checked_div(after).filter(|_| ratios.is_empty()) {
                    Some(restated) => waiting.push((from, day, restated)),
                    None => {
                        let basis = basis(&ratios);
                        settle(&mut waiting, basis, &mut close);
                        close(from, day, basis);
                    }
                }
                open = Some((day, Vec::new()));
            }
            if position <= Decimal::ZERO
                && let Some((from, ratios)) = open.take()
            {
                let basis = basis(&ratios);
                settle(&mut waiting, basis, &mut close);
                close(from, day, basis);
            }
        }
        // What is still held is on today's basis.
        settle(&mut waiting, None, &mut close);
    }
    periods
}

/// Closes the `waiting` holdings, last one first, from the basis of the holding `after` them.
fn settle(
    waiting: &mut Vec<(NaiveDate, NaiveDate, Decimal)>,
    after: Option<Basis>,
    close: &mut impl FnMut(NaiveDate, NaiveDate, Option<Basis>),
) {
    let mut after = after.unwrap_or(Basis::Ratio(Decimal::ONE));
    for (from, until, split) in waiting.drain(..).rev() {
        if let Basis::Ratio(ratio) = after {
            after = split
                .checked_mul(ratio)
                .map_or(Basis::Unknown, Basis::Ratio);
        }
        close(from, until, Some(after));
    }
}

/// The stored price of the day over the price paid, for an order in euros.
fn ratio(tx: &Transaction, prices: &HashMap<(String, NaiveDate), Decimal>) -> Option<Decimal> {
    let traded = matches!(
        tx.tx_type,
        Some(TransactionType::Buy | TransactionType::Sell)
    );
    let paid = tx.price_per_unit.filter(|price| *price > Decimal::ZERO)?;
    if !traded || !tx.native_currency.eq_ignore_ascii_case("EUR") || !in_euros(tx, paid) {
        return None;
    }
    let stored = prices.get(&(tx.ticker.clone()?, tx.date))?;
    stored
        .checked_div(paid)
        .filter(|ratio| *ratio > Decimal::ZERO)
}

/// Whether the cash the order moved, when its row carries it, is its shares at `paid`. A row may
/// give the unit price in the currency of the listing without saying so: its ratio would be an
/// exchange rate.
fn in_euros(tx: &Transaction, paid: Decimal) -> bool {
    let cost = tx
        .quantity
        .and_then(|shares| shares.abs().checked_mul(paid));
    tx.amount.is_zero() || cost.is_some_and(|cost| within(tx.amount.abs(), cost, SAME))
}

/// What `ratios`, in the order of their orders, say of the stored prices.
fn basis(ratios: &[Decimal]) -> Option<Basis> {
    let mut sorted = ratios.to_vec();
    sorted.sort();
    // The two in the middle: the same one twice for an odd count.
    let low = *sorted.get(sorted.len().checked_sub(1)? / 2)?;
    let high = *sorted.get(sorted.len() / 2)?;
    let median = low.checked_add(high)?.checked_div(Decimal::TWO)?;
    // Against both, so that two orders are compared with each other and not with their mean. An
    // order that stands out counts when it is the first or the last: a basis that changed while
    // the line was held leaves the orders of before on one side. In between, one price is off.
    let apart = |factor: Decimal| {
        let out = |ratio: &Decimal| !within(*ratio, low, factor) || !within(*ratio, high, factor);
        ratios.first().is_some_and(out) || ratios.last().is_some_and(out)
    };
    let same = within(low, Decimal::ONE, SAME) && within(high, Decimal::ONE, SAME);
    match ratios.len() {
        // Alone, it is compared with a price that would be the same.
        1 => (!within(median, Decimal::ONE, AGREE)).then_some(Basis::Ratio(median)),
        _ if same => apart(BREAK).then_some(Basis::Unknown),
        _ if apart(AGREE) => Some(Basis::Unknown),
        // The two in the middle may agree around the same price without both being within [`SAME`]
        // of it (1 and 1.4): the median still changes nothing, as for an odd count.
        _ => (!within(median, Decimal::ONE, SAME)).then_some(Basis::Ratio(median)),
    }
}

/// Whether each is within `factor` of the other.
fn within(a: Decimal, b: Decimal, factor: Decimal) -> bool {
    let bounded = |x: Decimal, y: Decimal| y.checked_mul(factor).is_some_and(|limit| x <= limit);
    bounded(a, b) && bounded(b, a)
}
