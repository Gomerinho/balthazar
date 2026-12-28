//! Each loan's own figures and schedule, stored beside the loans account's lines
//! (`ledger::crowdfunding_loans`), finished loans included.
//!
//! Read from the same `/portfolio` answer as the lines, with types of their own: the lines only
//! need a loan's value, this keeps everything the sidecar reports. A loan is a product and a
//! project key, as its line is: the sidecar's loans of one project (one per collection date) add
//! up, and the schedule, which names a project and a product, goes to that loan.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use super::names::display_name_or;
use super::portfolio::{LineKey, line_key};
use super::sync::PROVIDER;
use crate::ledger::crowdfunding_loans::{InstalmentRecord, LoanRecord, Product};

/// The loans and the schedule of a `/portfolio` answer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoanData {
    #[serde(default)]
    loans: Vec<SidecarLoan>,
    #[serde(default)]
    instalments: Vec<SidecarInstalment>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SidecarLoan {
    #[serde(default)]
    kind: Option<String>,
    name: String,
    #[serde(default)]
    status: Option<String>,
    collected_on: Option<NaiveDate>,
    maturity_on: Option<NaiveDate>,
    rate_percent: Option<Decimal>,
    invested_eur: Decimal,
    capital_repaid_eur: Decimal,
    repaid: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SidecarInstalment {
    project: String,
    kind: String,
    number: Option<i32>,
    status: String,
    paid: bool,
    due_on: Option<NaiveDate>,
    paid_on: Option<NaiveDate>,
    amount_eur: Option<Decimal>,
    capital_owed_before_eur: Option<Decimal>,
    interest_eur: Option<Decimal>,
    capital_eur: Option<Decimal>,
    bonus_eur: Option<Decimal>,
    penalty_eur: Option<Decimal>,
    #[serde(default)]
    extended: bool,
}

/// The loans and schedule of `answer`, or None when they cannot be read, a loan's amount invested or
/// repaid capital is negative, or a product is not exactly
/// `OPERATION` or `RENTAL`: a detail the sidecar got wrong
/// never holds up the lines, the wallet or the session, and the loans already stored are then left
/// as they were. Instalment amounts may be negative (a correction line): they are kept as LPB gives
/// them. Figures too large for their column are refused once added up ([`fits`]).
pub fn read(answer: &serde_json::Value) -> Option<LoanData> {
    let data = match LoanData::deserialize(answer) {
        Ok(data) => data,
        // The decoder's error stays out of the logs: it may quote the payload.
        Err(_) => {
            tracing::warn!(
                "Could not read the La Première Brique loans' details: loans not stored"
            );
            return None;
        }
    };
    if data
        .loans
        .iter()
        .any(|l| l.capital_repaid_eur < Decimal::ZERO || l.invested_eur < Decimal::ZERO)
    {
        tracing::warn!("La Première Brique returned a negative loan amount: loans not stored");
        return None;
    }
    let kinds = data
        .loans
        .iter()
        .map(|l| l.kind.as_deref().unwrap_or(Product::Operation.as_str()))
        .chain(data.instalments.iter().map(|i| i.kind.as_str()));
    for kind in kinds {
        // Exactly as the sidecar spells them: a variant spelling would group apart from its loan.
        if let Err(unknown) = kind.parse::<Product>() {
            tracing::warn!("La Première Brique returned an {unknown}: loans not stored");
            return None;
        }
    }
    Some(data)
}

/// The columns' lengths (`crowdfunding_loan`): a name the platform made longer is cut, never refused.
const PROJECT_KEY_MAX: usize = 200;
const NAME_MAX: usize = 255;
const STATUS_MAX: usize = 60;

/// The loan's status, absent when the platform gives none or a blank one.
fn status_of(loan: &SidecarLoan) -> Option<String> {
    loan.status
        .as_deref()
        .map(|status| cut(status, STATUS_MAX))
        .filter(|status| !status.is_empty())
}

fn cut(value: &str, max: usize) -> String {
    value.trim().chars().take(max).collect()
}

/// The largest rate and amount the columns hold: NUMERIC(9, 4) and NUMERIC(20, 8).
const RATE_LIMIT: Decimal = Decimal::from_parts(100_000, 0, 0, false, 0);
const AMOUNT_LIMIT: Decimal = Decimal::from_parts(3_567_587_328, 232, 0, false, 0);

/// Whether every rate and amount of the records, added up and rounded as the columns store them,
/// fits its column: one that does not would fail the whole import on PostgreSQL.
pub fn fits(records: &[LoanRecord]) -> bool {
    let amount = |v: &Decimal| v.round_dp(8).abs() < AMOUNT_LIMIT;
    records.iter().all(|r| {
        r.rate_percent
            .is_none_or(|rate| rate.round_dp(4).abs() < RATE_LIMIT)
            && amount(&r.invested_eur)
            && amount(&r.capital_repaid_eur)
            && r.instalments.iter().all(|i| {
                [
                    i.amount_eur,
                    i.capital_owed_before_eur,
                    i.interest_eur,
                    i.capital_eur,
                    i.bonus_eur,
                    i.penalty_eur,
                ]
                .iter()
                .flatten()
                .all(amount)
            })
    })
}

/// The loan's identity, its line's (`portfolio::line_key`), cut to the column.
fn key(kind: Option<&str>, project: &str) -> LineKey {
    let (product, key) = line_key(kind, project);
    (product, key.chars().take(PROJECT_KEY_MAX).collect())
}

/// One record per product and project. The sidecar's loans of one project are one loan bought
/// on several dates: their amounts add up, it is repaid once all of them are (or once its capital
/// is back with nothing left scheduled), and it keeps the first collection date and the last
/// maturity. Whether it is late is [`is_late`] on `today`. An instalment whose project has no loan
/// in this read is left out.
pub fn records(data: &LoanData, today: NaiveDate) -> Vec<LoanRecord> {
    let mut order: Vec<LineKey> = Vec::new();
    let mut loans: HashMap<LineKey, LoanRecord> = HashMap::new();
    for loan in &data.loans {
        let key = key(loan.kind.as_deref(), &loan.name);
        // `read` refuses an unknown product: none is left to skip here.
        let Ok(product) = Product::parse(&key.0) else {
            continue;
        };
        if key.1.is_empty() {
            continue;
        }
        match loans.get_mut(&key) {
            Some(record) => {
                record.invested_eur += loan.invested_eur;
                record.capital_repaid_eur += loan.capital_repaid_eur;
                record.repaid &= loan.repaid;
                if !loan.repaid {
                    // A part still running says what the loan is doing.
                    if let Some(status) = status_of(loan) {
                        record.status = Some(status);
                    }
                }
                record.rate_percent = record.rate_percent.or(loan.rate_percent);
                record.collected_on = min_date(record.collected_on, loan.collected_on);
                record.maturity_on = record.maturity_on.max(loan.maturity_on);
            }
            None => {
                order.push(key.clone());
                loans.insert(
                    key.clone(),
                    LoanRecord {
                        product,
                        project_key: key.1,
                        // Shown without LPB's emoji, as the line is; the key keeps its identity.
                        name: cut(&display_name_or(&loan.name, PROVIDER), NAME_MAX),
                        status: status_of(loan),
                        rate_percent: loan.rate_percent,
                        collected_on: loan.collected_on,
                        maturity_on: loan.maturity_on,
                        invested_eur: loan.invested_eur,
                        capital_repaid_eur: loan.capital_repaid_eur,
                        repaid: loan.repaid,
                        late: false,
                        instalments: Vec::new(),
                    },
                );
            }
        }
    }
    for line in &data.instalments {
        if let Some(record) = loans.get_mut(&key(Some(&line.kind), &line.project)) {
            record.instalments.push(InstalmentRecord {
                number: line.number,
                status: cut(&line.status, STATUS_MAX),
                paid: line.paid,
                due_on: line.due_on,
                paid_on: line.paid_on,
                amount_eur: line.amount_eur,
                capital_owed_before_eur: line.capital_owed_before_eur,
                capital_eur: line.capital_eur,
                interest_eur: line.interest_eur,
                bonus_eur: line.bonus_eur,
                penalty_eur: line.penalty_eur,
                extended: line.extended,
            });
        }
    }
    order
        .into_iter()
        .filter_map(|key| loans.remove(&key))
        .map(|mut record| {
            record.instalments = merge_parts(std::mem::take(&mut record.instalments));
            // An uncovered schedule says nothing about what is left: only LPB's own word then.
            record.repaid |= !record.instalments.is_empty() && is_settled(&record);
            record.late = !record.repaid && is_late(&record, today);
            record
        })
        .collect()
}

/// One instalment per rank: two subscriptions to one project are one loan, but LPB schedules each
/// on its own, so every rank comes once per subscription. Parts of one rank with the same due
/// date, status, payment date and extension add up into one line; parts that differ (one paid, the
/// other not) stay apart, so a half-paid rank still counts what was paid. A line without a rank or
/// a due date is never merged.
fn merge_parts(parts: Vec<InstalmentRecord>) -> Vec<InstalmentRecord> {
    let mut merged: Vec<InstalmentRecord> = Vec::with_capacity(parts.len());
    for part in parts {
        let same = |line: &&mut InstalmentRecord| {
            part.number.is_some()
                && part.due_on.is_some()
                && line.number == part.number
                && line.due_on == part.due_on
                && line.status == part.status
                && line.paid == part.paid
                && line.paid_on == part.paid_on
                && line.extended == part.extended
                // Parts add up only when the same amounts are known: a part whose figures are
                // unknown is not known to be zero, and stays apart rather than turn a zero part
                // into a known zero instalment.
                && known(line) == known(&part)
        };
        match merged.iter_mut().find(same) {
            Some(line) => {
                line.amount_eur = add(line.amount_eur, part.amount_eur);
                line.capital_owed_before_eur =
                    add(line.capital_owed_before_eur, part.capital_owed_before_eur);
                line.capital_eur = add(line.capital_eur, part.capital_eur);
                line.interest_eur = add(line.interest_eur, part.interest_eur);
                line.bonus_eur = add(line.bonus_eur, part.bonus_eur);
                line.penalty_eur = add(line.penalty_eur, part.penalty_eur);
            }
            None => merged.push(part),
        }
    }
    merged
}

/// Which of an instalment's amounts are known.
fn known(line: &InstalmentRecord) -> [bool; 6] {
    [
        line.amount_eur,
        line.capital_owed_before_eur,
        line.capital_eur,
        line.interest_eur,
        line.bonus_eur,
        line.penalty_eur,
    ]
    .map(|v| v.is_some())
}

fn add(a: Option<Decimal>, b: Option<Decimal>) -> Option<Decimal> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

/// LPB marks a loan "Remboursée" some time after its last repayment: one whose capital is all
/// back and that has nothing scheduled any more is already finished.
fn is_settled(record: &LoanRecord) -> bool {
    record.capital_repaid_eur >= record.invested_eur
        && !record
            .instalments
            .iter()
            .any(InstalmentRecord::is_scheduled)
}

/// Whether a running loan is late, as LPB's list of late loans has it. The export carries no such
/// status ("Statut" is only "Finalisée" or "Remboursée"), so it is read from the schedule: an
/// instalment still scheduled is past due, and the loan has gone into extension (an instalment
/// marked "Prolongation : oui"). A past instalment alone is not late at LPB (a loan whose interest
/// is capitalised lists zero instalments it does not ask for), nor is an extension with nothing yet
/// due. Checked loan by loan against LPB's list on a live account (37 of 37); LPB's own status
/// counter can differ from that list. Whether a given instalment is overdue is the read side's
/// `accounts::crowdfunding_loans::is_overdue`, which also leaves zero instalments out: a late loan
/// can have none overdue.
fn is_late(record: &LoanRecord, today: NaiveDate) -> bool {
    let past_due = record
        .instalments
        .iter()
        .any(|i| i.is_scheduled() && i.due_on.is_some_and(|due| due < today));
    past_due && record.instalments.iter().any(|i| i.extended)
}

fn min_date(a: Option<NaiveDate>, b: Option<NaiveDate>) -> Option<NaiveDate> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}
