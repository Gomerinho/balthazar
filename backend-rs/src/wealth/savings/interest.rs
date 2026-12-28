//! SavingsInterestService: the year's interest of a savings book under the règle de la
//! quinzaine. Read-only: nothing here writes a balance or a snapshot.

use crate::db::DbHandle;
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::Serialize;

use super::model::{RateBasis, SavingsConfig, SavingsProduct};
use crate::error::{AppError, AppResult};
use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::manual_ledger::sum_in_account_currency;
use crate::ledger::model::{Account, SnapshotSource, Transaction};
use crate::ledger::prices::PriceRead;
use crate::ledger::{snapshots, transactions};

/// SavingsInterestProjection.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavingsInterestProjection {
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub estimated_interest_ytd: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub projected_interest_full_year: Decimal,
    pub next_capitalization_date: NaiveDate,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub annual_rate_pct: Decimal,
    pub basis: RateBasis,
    pub net_of_tax: bool,
}

/// A regulated book is tax-exempt: a GROSS rate basis makes no sense for it.
pub fn validate(product: SavingsProduct, basis: RateBasis) -> AppResult<()> {
    if product.is_regulated() && basis == RateBasis::Gross {
        return Err(AppError::BadRequest(format!(
            "Regulated savings products ({}) must use a NET rate basis. \
             Their interest is tax-exempt; a GROSS/NET distinction does not apply.",
            product.as_str()
        )));
    }
    Ok(())
}

/// The net annual rate in percent; COMMERCIAL + GROSS loses its tax rate, 30% (PFU) by default.
pub fn effective_net_rate_pct(config: &SavingsConfig) -> Decimal {
    if config.product.is_regulated() || config.rate_basis == RateBasis::Net {
        return config.annual_rate;
    }
    let tax = config.tax_rate_pct.unwrap_or(Decimal::from(30));
    let retention = Decimal::ONE - divide(tax, Decimal::ONE_HUNDRED, 10, HALF_UP);
    set_scale(config.annual_rate * retention, 10, HALF_UP)
}

/// The 24 quinzaine starts of the year (the 1st and the 16th) and Jan 1 of the next.
fn quinzaine_starts(year: i32) -> Vec<NaiveDate> {
    let mut starts: Vec<NaiveDate> = (1..=12)
        .flat_map(|m| [1, 16].map(|d| NaiveDate::from_ymd_opt(year, m, d).expect("a valid day")))
        .collect();
    starts.push(NaiveDate::from_ymd_opt(year + 1, 1, 1).expect("a valid day"));
    starts
}

/// The quinzaine loop over the year's movements (date, signed amount): a deposit earns from the
/// next quinzaine, a withdrawal stops earning from the start of its own; interest-bearing capital
/// per quinzaine is floored at zero, and quinzaines after as_of are extrapolated at the capital
/// reached from all movements dated on or before as_of (floored at zero).
pub fn project(
    config: &SavingsConfig,
    starting_capital: Decimal,
    movements: &[(NaiveDate, Decimal)],
    as_of: NaiveDate,
) -> SavingsInterestProjection {
    let year = as_of.year();
    let divisor = Decimal::from(2400);
    let rate = effective_net_rate_pct(config);
    let starts = quinzaine_starts(year);
    let in_range = |from: NaiveDate, to: NaiveDate| {
        movements
            .iter()
            .filter(move |(d, _)| *d >= from && *d <= to)
            .map(|(_, a)| *a)
    };

    let mut ytd = Decimal::ZERO;
    let mut projected = Decimal::ZERO;
    let mut deposits = Decimal::ZERO;
    let mut withdrawals = Decimal::ZERO;
    let mut capital_at_as_of = starting_capital.max(Decimal::ZERO);
    for k in 0..24 {
        let start = starts[k];
        if start <= as_of {
            let end = starts[k + 1].pred_opt().expect("a valid day");
            let cutoff = end.min(as_of);
            withdrawals += in_range(start, cutoff)
                .filter(|a| a.is_sign_negative() && !a.is_zero())
                .map(|a| a.abs())
                .sum::<Decimal>();
            let capital = (starting_capital + deposits - withdrawals).max(Decimal::ZERO);
            let interest = divide(capital * rate, divisor, 10, HALF_UP);
            ytd += interest;
            projected += interest;
            deposits += in_range(start, cutoff)
                .filter(|a| a.is_sign_positive() && !a.is_zero())
                .sum::<Decimal>();
            capital_at_as_of = (starting_capital + deposits - withdrawals).max(Decimal::ZERO);
        } else {
            projected += divide(capital_at_as_of * rate, divisor, 10, HALF_UP);
        }
    }
    SavingsInterestProjection {
        estimated_interest_ytd: set_scale(ytd, 2, HALF_UP),
        projected_interest_full_year: set_scale(projected, 2, HALF_UP),
        next_capitalization_date: NaiveDate::from_ymd_opt(year, 12, 31).expect("a valid day"),
        annual_rate_pct: rate,
        basis: config.rate_basis,
        net_of_tax: config.rate_basis == RateBasis::Net,
    }
}

/// computeProjection: the opening capital is the year's earliest snapshot less the movements it
/// already contains, else the current balance less the year's net flows.
pub async fn compute_projection(
    conn: &mut DbHandle<'_>,
    account: &Account,
    config: &SavingsConfig,
    prices: &dyn PriceRead,
    as_of: NaiveDate,
) -> AppResult<SavingsInterestProjection> {
    validate(config.product, config.rate_basis)?;
    let year = as_of.year();
    let jan1 = NaiveDate::from_ymd_opt(year, 1, 1).expect("a valid day");
    let dec31 = NaiveDate::from_ymd_opt(year, 12, 31).expect("a valid day");
    let mut tx_rows =
        transactions::find_by_accounts_between(&mut *conn, &[account.id], jan1, dec31).await?;
    // The account's balance counts a row in another currency at its rate; so does its interest.
    for tx in &mut tx_rows {
        let amount = [(tx.native_currency.clone(), tx.amount)];
        tx.amount = sum_in_account_currency(&amount, &account.currency, prices).await?;
    }
    let movements: Vec<(NaiveDate, Decimal)> = tx_rows.iter().map(|t| (t.date, t.amount)).collect();
    let snapshots = snapshots::find_by_account_between(&mut *conn, account.id, jan1, as_of).await?;
    let is_eur = account.currency.eq_ignore_ascii_case("EUR");
    // `movements` and `account.current_balance` are in `account.currency`, while
    // `BalanceSnapshot.balance` is always EUR. Use `native_balance` when available (or EUR
    // `balance` on EUR accounts) so opening capital never mixes EUR with native movements.
    let anchor = snapshots.iter().find_map(|s| {
        let native = if is_eur {
            Some(s.native_balance.unwrap_or(s.balance))
        } else {
            s.native_balance
        };
        native.map(|bal| (s, bal))
    });
    let starting_capital = match anchor {
        Some((snap, anchor_balance)) => {
            // A figure the member typed or Finary gave says when: it does not hold the rows of its
            // day stored since. Any other point holds the whole day.
            let entered_at = match snap.source {
                SnapshotSource::Manual => {
                    Some(snap.statement_entered_at.unwrap_or(snap.created_at))
                }
                SnapshotSource::Derived => snap.statement_entered_at,
            };
            let holds = |t: &Transaction| {
                t.date < snap.date
                    || (t.date == snap.date && entered_at.is_none_or(|at| t.created_at <= at))
            };
            let booked: Decimal = tx_rows.iter().filter(|t| holds(t)).map(|t| t.amount).sum();
            anchor_balance - booked
        }
        None => {
            // Synced accounts reflect today's balance without future-dated transactions, whereas
            // manual-ledger accounts include all booked transactions in `current_balance`.
            let booked: Decimal = if account.is_manual {
                movements.iter().map(|(_, a)| *a).sum()
            } else {
                movements
                    .iter()
                    .filter(|(d, _)| *d <= as_of)
                    .map(|(_, a)| *a)
                    .sum()
            };
            account.current_balance - booked
        }
    };
    Ok(project(config, starting_capital, &movements, as_of))
}
