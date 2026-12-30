//! What an investment account earned over a period, money paid in or taken out left aside:
//! value at the end, less value at the start, less what went in. Nothing is estimated: an account
//! whose ledger or history does not prove the figure has none.

use std::collections::HashMap;

use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;

use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::holding_compute::{on_chain_quantity, transfer_leg_trade};
use crate::ledger::model::{
    Account, AccountHolding, AccountType, BalanceSnapshot, KIND_REWARD, Transaction,
    TransactionType,
};

/// How old the last known value may be to stand for the period's first day: a weekend, a holiday,
/// a few days without a sync.
const MAX_START_AGE_DAYS: u64 = 14;

/// The part of a wallet its movements may fail to explain, in percent of its value: since the
/// beginning, then since a past value.
const MAX_UNEXPLAINED_PERCENT: Decimal = Decimal::from_parts(5, 0, 0, false, 0);
const MAX_UNEXPLAINED_PERCENT_SINCE: Decimal = Decimal::ONE;

/// What an account is worth, and what that cost, in EUR at 100% of the account.
#[derive(Clone, Copy, Default)]
pub struct Worth {
    pub value: Decimal,
    pub invested: Decimal,
}

pub struct PeriodGain {
    pub gain: Decimal,
    /// What the gain is a percentage of: the value at the start, plus what was added since.
    pub base: Decimal,
}

/// What moves the shares or coins held.
enum Move {
    Buy,
    Sell,
    /// Crypto received or sent by a wallet, or the reward a network paid it.
    OnChain {
        signed: Decimal,
        reward: bool,
    },
    /// Money a line paid (a dividend, a compensation), or a tax on it: no share moves.
    Income,
    Tax,
    /// A movement of shares this module has no rule for.
    Unknown,
}

fn read(tx: &Transaction) -> Move {
    match transfer_leg_trade(tx).or(tx.tx_type) {
        Some(TransactionType::Buy) => return Move::Buy,
        Some(TransactionType::Sell) => return Move::Sell,
        Some(TransactionType::Dividend | TransactionType::Interest) => return Move::Income,
        Some(TransactionType::Fee) => return Move::Tax,
        Some(_) => return Move::Unknown,
        None => {}
    }
    match on_chain_quantity(tx) {
        Some(signed) => Move::OnChain {
            signed,
            reward: tx.kind.as_deref() == Some(KIND_REWARD),
        },
        None if tx.quantity.unwrap_or_default().is_zero() => Move::Income,
        None => Move::Unknown,
    }
}

/// Whether the account is one that can gain or lose: it holds lines, once did, or is of a type
/// that invests. A savings account's interest is no market gain. Cash alone has none either.
pub fn can_gain(
    account: &Account,
    lines: &[AccountHolding],
    moves: &[Transaction],
    value: Decimal,
) -> bool {
    if account.account_type.is_liability() || account.account_type == AccountType::PeerLoan {
        return false;
    }
    if !lines.is_empty() || !moves.is_empty() {
        return true;
    }
    (account.account_type.is_investment() || account.account_type == AccountType::EmployeeSavings)
        && value != Decimal::ZERO
        && account.cash_balance != Some(value)
}

/// The first day whose value may stand for the period's first one.
pub fn oldest_start(from: NaiveDate) -> NaiveDate {
    from.checked_sub_days(Days::new(MAX_START_AGE_DAYS))
        .unwrap_or(from)
}

/// The gain after `from` (since the beginning without one), or None when it cannot be known.
///
/// * `moves`: the account's rows that name a security, oldest first
/// * `past`: its snapshots from [`oldest_start`] to `from`, oldest first
pub fn period_gain(
    account: &Account,
    lines: &[AccountHolding],
    moves: &[Transaction],
    now: Worth,
    past: &[BalanceSnapshot],
    from: Option<NaiveDate>,
) -> Option<PeriodGain> {
    // The amounts of these rows are added to the account's euros.
    if moves.iter().any(|tx| tx.native_currency != "EUR") {
        return None;
    }
    let on_chain = moves
        .iter()
        .any(|tx| matches!(read(tx), Move::OnChain { .. }));
    if !on_chain && !cost_is_known(account, lines, moves, now) {
        return None;
    }
    // A snapshot does not say whether it was taken before or after that day's sale or transfer:
    // the last day without one is the start, and what moved since counts from there.
    let clean = |day: NaiveDate| {
        !moves.iter().any(|tx| {
            tx.date == day && matches!(read(tx), Move::Sell | Move::OnChain { .. } | Move::Unknown)
        })
    };
    let started = past.iter().rev().find(|s| clean(s.date));
    let (start, since) = match (from, started) {
        (None, _) => (Worth::default(), None),
        (Some(_), Some(s)) => {
            // A past day whose cost was not known is stored with the value in its place.
            if !on_chain
                && s.balance == s.invested_amount
                && !s.balance.is_zero()
                && (moves.is_empty() || held_on(moves, s.date))
            {
                return None;
            }
            let worth = Worth {
                value: s.balance,
                invested: s.invested_amount,
            };
            (worth, Some(s.date))
        }
        // Nothing known that day: right only when the account had not begun.
        (Some(from), None) if !moves.is_empty() && moves.iter().all(|tx| tx.date > from) => {
            (Worth::default(), None)
        }
        _ => return None,
    };
    let gain = if on_chain {
        now.value - start.value - paid_into_wallet(lines, moves, now.value, since)?
    } else {
        // What the lines held gained since the start, with what the sales and dividends brought:
        // both leave the account's cost and value alike, whatever becomes of the money.
        (now.value - now.invested) - (start.value - start.invested)
            + realised_and_paid(lines, moves, since)?
    };
    let paid_in = now.value - start.value - gain;
    Some(PeriodGain {
        gain,
        base: start.value + paid_in.max(Decimal::ZERO),
    })
}

/// Whether what the account cost is a figure of its own, not a stand-in for one.
fn cost_is_known(
    account: &Account,
    lines: &[AccountHolding],
    moves: &[Transaction],
    now: Worth,
) -> bool {
    // A synced exchange gives no purchase price: each coin starts at its price of the first sync.
    if account.account_type == AccountType::Crypto && !account.is_manual {
        return false;
    }
    // An account known by its balance alone costs what it is worth.
    if lines.is_empty() && moves.is_empty() {
        return now.value != now.invested;
    }
    lines.iter().all(|line| {
        line.average_buy_in.is_some()
            || (line.provider_value_eur.is_some() && line.provider_pnl_eur.is_some())
    })
}

/// Whether a line was held at the end of `day`.
fn held_on(moves: &[Transaction], day: NaiveDate) -> bool {
    let mut held: HashMap<&str, Decimal> = HashMap::new();
    for tx in moves.iter().filter(|tx| tx.date <= day) {
        let quantity = tx.quantity.unwrap_or_default().abs();
        let Some(ticker) = tx.ticker.as_deref() else {
            continue;
        };
        match read(tx) {
            Move::Buy => *held.entry(ticker).or_default() += quantity,
            Move::Sell => *held.entry(ticker).or_default() -= quantity,
            _ => {}
        }
    }
    held.values().any(|q| *q > Decimal::ZERO)
}

/// What a wallet received, less what it sent, at each day's price; rewards are earned, not paid
/// in. None when its movements do not explain what it holds. `since`: the day of the value it starts
/// from, None when it starts from nothing.
fn paid_into_wallet(
    lines: &[AccountHolding],
    moves: &[Transaction],
    value: Decimal,
    since: Option<NaiveDate>,
) -> Option<Decimal> {
    let inside = |date: NaiveDate| since.is_none_or(|since| date > since);
    let mut paid = Decimal::ZERO;
    let mut explained: HashMap<String, Decimal> = HashMap::new();
    for tx in moves {
        let Move::OnChain { signed, reward } = read(tx) else {
            return None;
        };
        *explained
            .entry(tx.ticker.as_deref()?.to_uppercase())
            .or_default() += signed;
        if inside(tx.date) && !reward {
            // The amount includes the network fee, which is spent, not taken out.
            paid += tx.amount + tx.fees.unwrap_or_default().abs();
        }
    }
    // Coins no movement explains came or went, they were not earned or lost. From nothing they are
    // counted at today's price; a past value may hold them already, so there they must be next to
    // nothing.
    let mut unexplained = Decimal::ZERO;
    for line in lines {
        let gap = line.quantity
            - explained
                .remove(&line.ticker.to_uppercase())
                .unwrap_or_default();
        if gap.is_zero() {
            continue;
        }
        let worth = gap * line.current_price?;
        if since.is_none() {
            paid += worth;
        }
        unexplained += worth.abs();
    }
    // Coins the movements left and the wallet no longer has have no price here, dust apart.
    let dust = Decimal::new(1, 4);
    if explained.values().any(|q| q.abs() > dust) {
        return None;
    }
    let allowed = if since.is_none() {
        MAX_UNEXPLAINED_PERCENT
    } else {
        MAX_UNEXPLAINED_PERCENT_SINCE
    };
    (unexplained * Decimal::ONE_HUNDRED <= value * allowed).then_some(paid)
}

#[derive(Default)]
struct Pool {
    shares: Decimal,
    cost: Decimal,
}

/// What the period's sales earned over what the shares sold had cost (their average, purchase fees
/// and taxes included), with what the lines paid. None when the trades do not add up to the shares
/// held, within 1%: a sale could be missing, and its gain with it.
fn realised_and_paid(
    lines: &[AccountHolding],
    moves: &[Transaction],
    since: Option<NaiveDate>,
) -> Option<Decimal> {
    // A trade names its line by its ticker, or by its ISIN while no ticker was known for it.
    let mut names: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some(isin) = &line.isin {
            names.insert(isin.to_uppercase(), line.ticker.to_uppercase());
        }
    }
    let mut trades: Vec<(&Transaction, Move)> = moves.iter().map(|tx| (tx, read(tx))).collect();
    // Purchases first within a day: selling what was bought that day is no shortfall.
    trades.sort_by_key(|(tx, m)| (tx.date, matches!(m, Move::Sell)));

    let inside = |date: NaiveDate| since.is_none_or(|since| date > since);
    let close = |gap: Decimal, whole: Decimal| gap.abs() * Decimal::ONE_HUNDRED <= whole;
    let mut pools: HashMap<String, Pool> = HashMap::new();
    let mut earned = Decimal::ZERO;
    for (tx, m) in trades {
        let ticker = tx.ticker.as_deref()?.to_uppercase();
        let pool = pools
            .entry(names.get(&ticker).cloned().unwrap_or(ticker))
            .or_default();
        // Some banks write a fee as a negative amount.
        let fees = tx.fees.unwrap_or_default().abs();
        match m {
            Move::Buy => {
                let quantity = tx.quantity?.abs();
                pool.shares += quantity;
                let cost = quantity * tx.price_per_unit? + fees;
                pool.cost += cost;
                // A reward costs its price that day, and is earned.
                if tx.kind.as_deref() == Some(KIND_REWARD) && inside(tx.date) {
                    earned += cost;
                }
            }
            Move::Sell => {
                let quantity = tx.quantity?.abs();
                if quantity > pool.shares && !close(quantity - pool.shares, quantity) {
                    return None;
                }
                let sold = quantity.min(pool.shares);
                let cost = if pool.shares > Decimal::ZERO {
                    divide(pool.cost * sold, pool.shares, 8, HALF_UP)
                } else {
                    Decimal::ZERO
                };
                pool.shares -= sold;
                pool.cost -= cost;
                if inside(tx.date) {
                    earned += quantity * tx.price_per_unit? - fees - cost;
                }
            }
            Move::Income if inside(tx.date) => earned += tx.amount,
            Move::Tax if pool.shares > Decimal::ZERO => pool.cost += tx.amount.abs(),
            Move::Income | Move::Tax => {}
            Move::OnChain { .. } | Move::Unknown => return None,
        }
    }
    for line in lines {
        let shares = pools
            .remove(&line.ticker.to_uppercase())
            .unwrap_or_default()
            .shares;
        if !close(shares - line.quantity, line.quantity) {
            return None;
        }
    }
    let dust = Decimal::new(1, 4);
    pools
        .values()
        .all(|pool| pool.shares <= dust)
        .then(|| set_scale(earned, 8, HALF_UP))
}
