//! The loans of a crowdfunding account, read for its positions, its finished loans, its coming
//! instalments and a loan's own page. What the platform reports is stored
//! (`ledger::crowdfunding_loans`); everything below is computed on each read, gross of tax.

use std::collections::HashMap;

use axum::extract::{RawQuery, State};
use chrono::{DateTime, Months, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Serialize;

use crate::AppState;
use crate::accounts::query::Params;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::json::Path;
use crate::http::routes::Routes;
use crate::ledger::accounts;
use crate::ledger::crowdfunding_loans::{
    self, InstalmentRecord, Product, Provider, StoredInstalment, StoredLoan,
};
use crate::ledger::decimal::{HALF_UP, divide};

const DEFAULT_MONTHS: i32 = 12;
const MAX_MONTHS: u32 = 120;
const PERCENT_SCALE: u32 = 2;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/accounts/{id}/loans", list)
        .get("/api/accounts/{id}/loans/repayments", repayments)
        .get("/api/accounts/{id}/loans/{loanId}", detail)
        .get("/api/accounts/{id}/instalments/upcoming", upcoming);
}

/// Where a loan stands, the one word the loan sheet shows: finished (repaid), late, or ongoing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LoanState {
    Ongoing,
    Late,
    Finished,
}

impl LoanState {
    fn of(loan: &StoredLoan) -> Self {
        if loan.repaid {
            Self::Finished
        } else if loan.late {
            Self::Late
        } else {
            Self::Ongoing
        }
    }
}

/// A loan with what it has paid so far.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoanSummary {
    pub id: i64,
    pub provider: Provider,
    pub product: Product,
    /// `ONGOING`, `LATE` or `FINISHED`: the import's judgement (`repaid`, `late`), in one field.
    pub state: LoanState,
    /// The ticker of the account's line for this loan while capital is still owed (the line's key,
    /// whatever the last import read): a loan is in the account's positions when its ticker is
    /// among the account's holdings.
    pub ticker: Option<String>,
    pub name: String,
    /// The platform's word for the loan, when it gives one.
    pub status: Option<String>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub rate_percent: Option<Decimal>,
    pub collected_on: Option<NaiveDate>,
    pub maturity_on: Option<NaiveDate>,
    #[serde(with = "crate::accounts::jdecimal")]
    pub invested_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    pub capital_repaid_eur: Decimal,
    /// Invested minus repaid; 0 once the loan is repaid.
    #[serde(with = "crate::accounts::jdecimal")]
    pub remaining_eur: Decimal,
    /// What the paid instalments paid on top of the capital: interest, bonus and late-payment
    /// penalty, which all count as interest.
    #[serde(with = "crate::accounts::jdecimal")]
    pub interest_eur: Decimal,
    /// The bonus and penalty already in `interest_eur`, for the detail.
    #[serde(with = "crate::accounts::jdecimal")]
    pub bonus_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    pub penalty_eur: Decimal,
    /// The gain: `interest_eur`.
    #[serde(with = "crate::accounts::jdecimal")]
    pub gain_eur: Decimal,
    /// Gain ÷ invested, in percent; absent when nothing was invested.
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub gain_percent: Option<Decimal>,
    /// For a repaid loan only: repaid + interest (bonus and penalty included) − invested.
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub realized_eur: Option<Decimal>,
    pub repaid: bool,
    /// As the last import judged it (`premiere_brique::loans::is_late`).
    pub late: bool,
    /// For a late loan: its oldest overdue instalment's due date, or, with none (only zero
    /// instalments past due), its first instalment in extension. Absent when it is not late.
    pub late_since: Option<NaiveDate>,
    /// How many instalments are overdue (0 unless the loan is late).
    pub overdue_count: usize,
    pub next_due_on: Option<NaiveDate>,
    pub last_synced_at: DateTime<Utc>,
    /// The loan's details are older than the account's last import: the loan was not in that
    /// export, or the import could not read the loans' details. Its line, if any, is still the
    /// account's (`ticker`): show it with its date, do not drop it.
    pub stale: bool,
}

/// One instalment of a loan's schedule, paid or scheduled. Amounts are gross.
#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalmentView {
    pub number: Option<i32>,
    /// The platform's own wording, shown as it is.
    pub status: String,
    pub paid: bool,
    /// Scheduled, its due date past, on a loan that is late, and not a zero instalment.
    pub overdue: bool,
    pub due_on: Option<NaiveDate>,
    pub paid_on: Option<NaiveDate>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub amount_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub capital_owed_before_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub capital_eur: Option<Decimal>,
    /// Interest, bonus and penalty; absent when the platform gave none of them.
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub interest_eur: Option<Decimal>,
    /// The bonus and penalty already in `interest_eur`, for the detail.
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub bonus_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub penalty_eur: Option<Decimal>,
    /// Falls in an extension of the loan.
    pub extended: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoanDetail {
    #[serde(flatten)]
    pub loan: LoanSummary,
    /// The whole schedule, by due date.
    pub instalments: Vec<InstalmentView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingInstalment {
    pub loan_id: i64,
    pub name: String,
    pub product: Product,
    #[serde(flatten)]
    pub instalment: InstalmentView,
}

/// An instalment is overdue only on a late loan (`loan_late`): a past one on any other loan is
/// not what the platform calls late, and a repaid loan owes nothing.
fn view(line: &InstalmentRecord, loan_late: bool, today: NaiveDate) -> InstalmentView {
    InstalmentView {
        number: line.number,
        status: line.status.clone(),
        paid: line.paid,
        overdue: loan_late && is_overdue(line, today),
        due_on: line.due_on,
        paid_on: line.paid_on,
        amount_eur: line.amount_eur,
        capital_owed_before_eur: line.capital_owed_before_eur,
        capital_eur: line.capital_eur,
        interest_eur: interest_of(line),
        bonus_eur: line.bonus_eur,
        penalty_eur: line.penalty_eur,
        extended: line.extended,
    }
}

/// The ticker its platform's import gives the loan's line in the account.
fn line_ticker(provider: Provider, product: Product, project_key: &str) -> String {
    match provider {
        Provider::PremiereBrique => {
            crowdfunding_loans::premiere_brique_line_ticker(product.as_str(), project_key)
        }
    }
}

/// One month of repayments, for the account page's chart.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthRepayment {
    /// `YYYY-MM`.
    pub month: String,
    /// The capital paid back that month.
    #[serde(with = "crate::accounts::jdecimal")]
    pub capital_eur: Decimal,
    /// The interest, bonus and penalty paid that month, as `interestEur` counts them.
    #[serde(with = "crate::accounts::jdecimal")]
    pub gain_eur: Decimal,
    /// A paid line of the month gave no capital: `capital_eur` counts only the known ones.
    pub capital_partial: bool,
    /// A paid line of the month gave no interest, bonus nor penalty (its `interestEur` is
    /// unknown): `gain_eur` counts only the known ones. An unknown part is never counted as 0.
    pub gain_partial: bool,
}

/// The paid instalments added up by the month of their payment (of their due date when the
/// platform gave no payment date), oldest first; a month without a payment has no entry, and a
/// scheduled instalment never counts. A line already paid was paid by `today`: one dated later
/// (paid ahead of a due date to come) counts this month, never in a month to come.
fn by_month<'a>(
    lines: impl Iterator<Item = &'a InstalmentRecord>,
    today: NaiveDate,
) -> Vec<MonthRepayment> {
    let mut months: std::collections::BTreeMap<String, MonthRepayment> =
        std::collections::BTreeMap::new();
    for line in lines.filter(|line| line.paid) {
        // A paid line the platform gave no payment date goes to its due month: it was paid, and
        // the loan's interest counts it.
        let Some(paid_on) = line.paid_on.or(line.due_on) else {
            continue;
        };
        let key = paid_on.min(today).format("%Y-%m").to_string();
        let month = months.entry(key.clone()).or_insert_with(|| MonthRepayment {
            month: key,
            capital_eur: Decimal::ZERO,
            gain_eur: Decimal::ZERO,
            capital_partial: false,
            gain_partial: false,
        });
        // A part the platform gave no amount for is unknown: the month says so, never adds 0.
        match line.capital_eur {
            Some(capital) => month.capital_eur += capital,
            None => month.capital_partial = true,
        }
        // Unknown as `interestEur` is (interest, bonus and penalty all left out), so that the
        // account's months and a loan's sheet, which reads `interestEur`, agree.
        match interest_of(line) {
            Some(gain) => month.gain_eur += gain,
            None => month.gain_partial = true,
        }
    }
    months.into_values().collect()
}

/// An instalment's interest, its bonus and late-payment penalty included: both count as interest.
fn interest_of(line: &InstalmentRecord) -> Option<Decimal> {
    [line.interest_eur, line.bonus_eur, line.penalty_eur]
        .into_iter()
        .flatten()
        .reduce(|a, b| a + b)
}

/// Still to be paid: scheduled from today on, or overdue on a late loan, and never a zero
/// instalment (capitalised interest the platform does not ask for). A repaid loan owes nothing,
/// whatever its schedule still says.
fn is_coming(line: &InstalmentRecord, loan: &StoredLoan, today: NaiveDate) -> bool {
    !loan.repaid
        && line.is_scheduled()
        && !is_zero(line)
        && line
            .due_on
            .is_some_and(|due| due >= today || (loan.late && is_overdue(line, today)))
}

/// Scheduled, past due and not a zero instalment. A zero one (amount, capital, interest, bonus
/// and penalty all 0) is capitalised interest the platform does not ask for: never overdue.
fn is_overdue(line: &InstalmentRecord, today: NaiveDate) -> bool {
    line.is_scheduled() && line.due_on.is_some_and(|due| due < today) && !is_zero(line)
}

fn is_zero(line: &InstalmentRecord) -> bool {
    // A line with no amount at all is not known to be zero: it stays due.
    let amounts: Vec<Decimal> = [
        line.amount_eur,
        line.capital_eur,
        line.interest_eur,
        line.bonus_eur,
        line.penalty_eur,
    ]
    .into_iter()
    .flatten()
    .collect();
    !amounts.is_empty() && amounts.iter().all(Decimal::is_zero)
}

/// A loan's figures from its stored row and its instalments.
fn summarize(loan: StoredLoan, schedule: &[&InstalmentRecord], today: NaiveDate) -> LoanSummary {
    let sum = |part: fn(&InstalmentRecord) -> Option<Decimal>| -> Decimal {
        schedule
            .iter()
            .filter(|line| line.paid)
            .filter_map(|line| part(line))
            .sum()
    };
    let interest = sum(interest_of);
    let bonus = sum(|l| l.bonus_eur);
    let penalty = sum(|l| l.penalty_eur);
    let gain = interest;
    let remaining = if loan.repaid {
        Decimal::ZERO
    } else {
        (loan.invested_eur - loan.capital_repaid_eur).max(Decimal::ZERO)
    };
    let gain_percent = (loan.invested_eur > Decimal::ZERO).then(|| {
        divide(
            gain * Decimal::ONE_HUNDRED,
            loan.invested_eur,
            PERCENT_SCALE,
            HALF_UP,
        )
    });
    let next_due_on = schedule
        .iter()
        .filter(|line| is_coming(line, &loan, today))
        .filter_map(|line| line.due_on)
        .min();
    let overdue: Vec<NaiveDate> = if loan.late {
        schedule
            .iter()
            .filter(|line| is_overdue(line, today))
            .filter_map(|line| line.due_on)
            .collect()
    } else {
        Vec::new()
    };
    // With nothing overdue (only zero instalments past due), the first instalment in extension
    // already due, or else the oldest one past due: never a date to come.
    let past = |line: &&&InstalmentRecord| {
        line.is_scheduled() && line.due_on.is_some_and(|due| due < today)
    };
    let late_since = loan.late.then(|| {
        overdue
            .iter()
            .min()
            .copied()
            .or_else(|| {
                schedule
                    .iter()
                    .filter(|line| line.extended && line.due_on.is_some_and(|due| due < today))
                    .filter_map(|line| line.due_on)
                    .min()
            })
            .or_else(|| {
                schedule
                    .iter()
                    .filter(past)
                    .filter_map(|line| line.due_on)
                    .min()
            })
    });
    LoanSummary {
        // Unknown, not 0, when no payment of the loan was read: its interest is not established.
        realized_eur: (loan.repaid && schedule.iter().any(|line| line.paid))
            .then(|| loan.capital_repaid_eur + interest - loan.invested_eur),
        late: loan.late,
        late_since: late_since.flatten(),
        overdue_count: overdue.len(),
        id: loan.id,
        state: LoanState::of(&loan),
        ticker: (remaining > Decimal::ZERO)
            .then(|| line_ticker(loan.provider, loan.product, &loan.project_key)),
        provider: loan.provider,
        product: loan.product,
        name: loan.name,
        status: loan.status,
        rate_percent: loan.rate_percent,
        collected_on: loan.collected_on,
        maturity_on: loan.maturity_on,
        invested_eur: loan.invested_eur,
        capital_repaid_eur: loan.capital_repaid_eur,
        remaining_eur: remaining,
        interest_eur: interest,
        bonus_eur: bonus,
        penalty_eur: penalty,
        gain_eur: gain,
        gain_percent,
        repaid: loan.repaid,
        next_due_on,
        last_synced_at: loan.last_synced_at,
        stale: false,
    }
}

/// Marks the loan `stale` when the account's last import did not write it.
fn with_import(mut loan: LoanSummary, last_import: Option<DateTime<Utc>>) -> LoanSummary {
    loan.stale = last_import.is_some_and(|at| loan.last_synced_at < at);
    loan
}

fn by_loan(instalments: &[StoredInstalment]) -> HashMap<i64, Vec<&InstalmentRecord>> {
    let mut map: HashMap<i64, Vec<&InstalmentRecord>> = HashMap::new();
    for line in instalments {
        map.entry(line.loan_id).or_default().push(&line.instalment);
    }
    map
}

/// Every loan of the account, running and finished.
async fn list(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<LoanSummary>>> {
    // The owner's: a crowdfunding account takes no co-owner (ownership shares are refused on it).
    let account = accounts::get_or_throw(&state.db, id, auth.member_id).await?;
    let loans = crowdfunding_loans::find_by_account(&state.db, account.id).await?;
    let instalments = crowdfunding_loans::instalments(&state.db, account.id, None).await?;
    let schedules = by_loan(&instalments);
    let today = state.clock.today();
    let latest = account.last_synced_at;
    Ok(axum::Json(
        loans
            .into_iter()
            .map(|loan| {
                let schedule = schedules.get(&loan.id).map_or(&[][..], Vec::as_slice);
                with_import(summarize(loan, schedule, today), latest)
            })
            .collect(),
    ))
}

/// One loan and its whole schedule.
async fn detail(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, loan_id)): Path<(i64, i64)>,
) -> AppResult<axum::Json<LoanDetail>> {
    // The owner's: a crowdfunding account takes no co-owner (ownership shares are refused on it).
    let account = accounts::get_or_throw(&state.db, id, auth.member_id).await?;
    let loan = crowdfunding_loans::find_one(&state.db, account.id, loan_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Loan not found".to_owned()))?;
    let instalments = crowdfunding_loans::instalments(&state.db, account.id, Some(loan.id)).await?;
    let schedule: Vec<&InstalmentRecord> = instalments.iter().map(|i| &i.instalment).collect();
    let today = state.clock.today();
    let latest = account.last_synced_at;
    Ok(axum::Json(LoanDetail {
        instalments: schedule
            .iter()
            .map(|line| view(line, loan.late, today))
            .collect(),
        loan: with_import(summarize(loan, &schedule, today), latest),
    }))
}

/// What the account's loans paid back each past month: one entry per month with a payment.
async fn repayments(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<MonthRepayment>>> {
    // The owner's: a crowdfunding account takes no co-owner (ownership shares are refused on it).
    let account = accounts::get_or_throw(&state.db, id, auth.member_id).await?;
    let instalments = crowdfunding_loans::instalments(&state.db, account.id, None).await?;
    Ok(axum::Json(by_month(
        instalments.iter().map(|line| &line.instalment),
        state.clock.today(),
    )))
}

/// The instalments still to be paid (`is_coming`) due within `months` (12 by default), by due
/// date: the overdue ones of late loans come first.
async fn upcoming(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
    RawQuery(query): RawQuery,
) -> AppResult<axum::Json<Vec<UpcomingInstalment>>> {
    let months = Params::parse(query.as_deref()).int("months", DEFAULT_MONTHS)?;
    let months = u32::try_from(months).unwrap_or(0);
    if !(1..=MAX_MONTHS).contains(&months) {
        return Err(AppError::BadRequest(format!(
            "months must be between 1 and {MAX_MONTHS}"
        )));
    }
    // The owner's: a crowdfunding account takes no co-owner (ownership shares are refused on it).
    let account = accounts::get_or_throw(&state.db, id, auth.member_id).await?;
    let today = state.clock.today();
    let until = today
        .checked_add_months(Months::new(months))
        .unwrap_or(NaiveDate::MAX);
    let loans: HashMap<i64, StoredLoan> =
        crowdfunding_loans::find_by_account(&state.db, account.id)
            .await?
            .into_iter()
            .map(|loan| (loan.id, loan))
            .collect();
    let mut coming: Vec<UpcomingInstalment> =
        crowdfunding_loans::instalments(&state.db, account.id, None)
            .await?
            .iter()
            .filter(|line| line.instalment.due_on.is_some_and(|due| due <= until))
            .filter_map(|line| {
                let loan = loans.get(&line.loan_id)?;
                is_coming(&line.instalment, loan, today).then(|| UpcomingInstalment {
                    loan_id: loan.id,
                    name: loan.name.clone(),
                    product: loan.product,
                    instalment: view(&line.instalment, loan.late, today),
                })
            })
            .collect();
    coming.sort_by_key(|line| (line.instalment.due_on, line.loan_id, line.instalment.number));
    Ok(axum::Json(coming))
}
