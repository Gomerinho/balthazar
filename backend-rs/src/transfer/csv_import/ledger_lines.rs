//! Cash lines of a bank or card statement (LedgerRowMapper, and the cash half of
//! TransactionImportService): one row to an unsaved DEPOSIT or WITHDRAWAL, the header guesses of
//! a statement, and the one-for-one removal of the lines an account already holds.

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::csv::{self, CsvDialect};
use super::{ColumnMapping, cell};
use chrono::NaiveDate;

use crate::ledger::decimal::HALF_UP;
use crate::ledger::model::{NewTransaction, TransactionType};
use crate::ledger::sync_values::{java_is_blank, java_trim};
use crate::sync::simplefin::currency;

const DESCRIPTION_MAX: usize = 255;
const PLACEHOLDER_LABEL: &str = "CSV import";
/// `amount` is NUMERIC(20,8): 8 decimal places and 12 integer digits. Rounding to 8 decimals
/// before checking keeps a value like `999999999999.999999995` from overflowing PostgreSQL.
pub(super) const LEDGER_SCALE: u32 = 8;
pub(super) const LEDGER_LIMIT: Decimal = Decimal::from_parts(0xD4A5_1000, 0xE8, 0, false, 0);

/// Java's `\s+` replaced by one space, then trimmed: ASCII whitespace only.
fn collapse(raw: &str) -> String {
    let words: Vec<&str> = raw
        .split([' ', '\t', '\n', '\x0B', '\x0C', '\r'])
        .filter(|w| !w.is_empty())
        .collect();
    java_trim(&words.join(" ")).to_owned()
}

fn description(raw: Option<&str>) -> String {
    match raw {
        Some(raw) if !java_is_blank(raw) => collapse(raw).chars().take(DESCRIPTION_MAX).collect(),
        _ => PLACEHOLDER_LABEL.to_owned(),
    }
}

/// An ISO code from the cell, else the account's currency: a symbol or a word would break FX
/// conversion, and a long one would fail the commit.
fn currency_of(raw: Option<&str>, fallback: &str) -> String {
    raw.filter(|r| !java_is_blank(r))
        .map(|r| java_trim(r).to_uppercase())
        .filter(|code| currency::is_known(code))
        .unwrap_or_else(|| fallback.to_owned())
}

fn decimal_cell(
    raw: Option<&str>,
    dialect: &CsvDialect,
    field: &str,
) -> Result<Option<Decimal>, String> {
    csv::parse_decimal(raw, dialect.decimal)
        .map_err(|_| format!("Invalid {field} '{}'", raw.unwrap_or("null")))
}

fn resolve_amount(
    row: &[String],
    mapping: &ColumnMapping,
    dialect: &CsvDialect,
) -> Result<Decimal, String> {
    const TOO_LARGE: &str = "Amount is too large";
    let amount = match decimal_cell(cell(row, mapping.amount).as_deref(), dialect, "amount")? {
        Some(amount) => amount,
        None => {
            let debit = decimal_cell(cell(row, mapping.debit).as_deref(), dialect, "debit")?;
            let credit = decimal_cell(cell(row, mapping.credit).as_deref(), dialect, "credit")?;
            if debit.is_none() && credit.is_none() {
                return Err("Missing amount (or debit/credit)".into());
            }
            credit
                .unwrap_or_default()
                .abs()
                .checked_sub(debit.unwrap_or_default().abs())
                .ok_or(TOO_LARGE)?
        }
    };
    let amount = amount.round_dp_with_strategy(LEDGER_SCALE, HALF_UP);
    if amount.is_zero() {
        return Err("Amount is zero".into());
    }
    if amount.abs() >= LEDGER_LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(amount)
}

/// LedgerRowMapper.map: a signed amount, DEPOSIT when money comes in and WITHDRAWAL when it goes
/// out, the shape a hand-typed line has. A debit is an outflow whatever sign the bank printed;
/// `invert_sign` flips the result for exports that list purchases as positive figures.
pub fn map_row(
    row: &[String],
    mapping: &ColumnMapping,
    dialect: &CsvDialect,
    invert_sign: bool,
    account: (i64, &str),
) -> Result<NewTransaction, String> {
    let date_raw = cell(row, mapping.date);
    let date = csv::parse_date(date_raw.as_deref(), &dialect.date_format)
        .map_err(|_| format!("Invalid date '{}'", date_raw.as_deref().unwrap_or("null")))?
        .ok_or("Missing date")?;
    let mut amount = resolve_amount(row, mapping, dialect)?;
    if invert_sign {
        amount = -amount;
    }
    let (account_id, account_currency) = account;
    let mut tx = NewTransaction::new(
        account_id,
        date,
        description(cell(row, mapping.description).as_deref()),
        amount,
    );
    tx.tx_type = Some(if amount.is_sign_positive() {
        TransactionType::Deposit
    } else {
        TransactionType::Withdrawal
    });
    tx.is_manual = true;
    tx.native_currency = currency_of(cell(row, mapping.currency).as_deref(), account_currency);
    Ok(tx)
}

/// guessCashMapping. Debit is tested before amount because French exports title it "Montant
/// débit"; "date de valeur" loses to the first date column, the booking date in every export
/// seen so far.
pub fn guess_mapping(header: &[String]) -> ColumnMapping {
    let mut m = ColumnMapping::default();
    let has = |h: &str, words: &[&str]| words.iter().any(|w| h.contains(w));
    for (i, cell) in header.iter().enumerate() {
        let i = Some(i as i64);
        let h = java_trim(&cell.to_lowercase()).to_owned();
        if h.contains("date") {
            if m.date.is_none() {
                m.date = i;
            }
        } else if m.debit.is_none() && has(&h, &["débit", "debit", "sortie", "withdrawal"]) {
            m.debit = i;
        } else if m.credit.is_none() && has(&h, &["crédit", "credit", "entrée", "deposit"]) {
            m.credit = i;
        } else if m.currency.is_none() && has(&h, &["currency", "devise"]) {
            m.currency = i;
        } else if m.amount.is_none() && has(&h, &["amount", "montant"]) {
            m.amount = i;
        } else if m.description.is_none()
            && has(
                &h,
                &[
                    "libell",
                    "label",
                    "description",
                    "intitul",
                    "opération",
                    "operation",
                    "payee",
                    "bénéficiaire",
                ],
            )
        {
            m.description = i;
        }
    }
    if m.debit.is_some() || m.credit.is_some() {
        m.amount = None;
    }
    m
}

fn line_key(date: NaiveDate, amount: Decimal, label: &str) -> String {
    format!(
        "{date}|{}|{}",
        amount.normalize(),
        collapse(label).to_lowercase()
    )
}

/// The lines the account does not hold yet: same date, same amount, same label once case and
/// spacing are ignored. One for one: two identical coffees on one day in the file against one
/// already stored leave one to import, so a genuine repeat inside a statement is never lost.
pub fn without_held(
    mapped: Vec<NewTransaction>,
    existing: &[(NaiveDate, Decimal, String)],
) -> Vec<NewTransaction> {
    let mut held: HashMap<String, usize> = HashMap::new();
    for (date, amount, label) in existing {
        *held.entry(line_key(*date, *amount, label)).or_default() += 1;
    }
    mapped
        .into_iter()
        .filter(|tx| {
            let key = line_key(tx.date, tx.amount, &tx.description);
            match held.get_mut(&key) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    false
                }
                _ => true,
            }
        })
        .collect()
}
