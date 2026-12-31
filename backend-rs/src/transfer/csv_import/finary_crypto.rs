//! The CSV export of a Finary Crypto account, recognised by its header. The file says what every
//! column means, so nothing is mapped: a purchase or a sale in euros, a staking reward or a withdrawal to
//! another wallet. Anything else is reported on its row, never guessed.

use std::collections::HashSet;

use chrono::{DateTime, FixedOffset, NaiveDate};
use rust_decimal::Decimal;

use super::csv::{self, DecimalStyle};
use super::{ImportResult, OUT_OF_RANGE, RowError, fit_numeric_20_8};
use crate::AppState;
use crate::error::AppResult;
use crate::ledger::holding_compute::{self, KIND_CRYPTO_WITHDRAWAL};
use crate::ledger::model::{Account, KIND_REWARD, NewTransaction, TransactionType};
use crate::ledger::sync_values::java_trim;
use crate::ledger::{accounts, transactions};

pub const DELIMITER: char = ',';

const HEADER: [&str; 14] = [
    "type",
    "date",
    "timezone",
    "received_amount",
    "received_currency",
    "sent_amount",
    "sent_currency",
    "fee_amount",
    "fee_currency",
    "description",
    "address",
    "transaction_hash",
    "external_id",
    "eur_value",
];

/// Whether the file is this export, whatever its other cells made the delimiter guess.
pub fn recognises(content: &str) -> bool {
    let first_line = content.lines().next().unwrap_or_default();
    csv::parse(first_line, DELIMITER)
        .first()
        .is_some_and(|row| row.iter().map(|cell| java_trim(cell)).eq(HEADER))
}

/// Imports the rows the account does not hold yet, known by the identifier Finary gives each.
pub async fn import(state: &AppState, account: &Account, content: &str) -> AppResult<ImportResult> {
    let rows = csv::parse(content, DELIMITER);
    let mut mapped = Vec::new();
    let mut errors = Vec::new();
    for (row_number, row) in (2..).zip(rows.iter().skip(1)) {
        let read = instant(row).and_then(|at| {
            let date = at.with_timezone(&state.clock.zone()).date_naive();
            Ok((at, map_row(row, account.id, date)?))
        });
        match read {
            Ok(operation) => mapped.push(operation),
            Err(message) => errors.push(RowError {
                row_number,
                message,
            }),
        }
    }
    // The ledger keeps the day only: rows of one day are read back in the order they are written.
    mapped.sort_by_key(|(at, _)| *at);
    let ids: Vec<String> = mapped
        .iter()
        .filter_map(|(_, tx)| tx.external_id.clone())
        .collect();
    let now = state.clock.now();
    let mut db_tx = state.db.begin().await?;
    // Two imports of one file wait for each other here, so the second one sees the first's rows.
    accounts::get_or_throw(&mut db_tx, account.id, account.member_id).await?;
    // `importable_account` checked the account.
    let mut held: HashSet<String> = crate::db::query_scalar(crate::db::sql_any_member!(
        "SELECT external_id FROM \"transaction\" WHERE account_id = ?1 AND external_id IN (SELECT value FROM json_each(?2))"
    ))
    .bind(account.id)
    .bind(ids.as_slice())
    .fetch_all(&mut db_tx)
    .await?
    .into_iter()
    .collect();
    let mapped_count = mapped.len();
    let to_save: Vec<NewTransaction> = mapped
        .into_iter()
        .map(|(_, tx)| tx)
        .filter(|tx| tx.external_id.clone().is_some_and(|id| held.insert(id)))
        .collect();
    if !to_save.is_empty() {
        transactions::insert_batch(&mut db_tx.as_handle(), &to_save, now).await?;
        holding_compute::recompute_holdings(&mut db_tx.as_handle(), account.id, now).await?;
    }
    db_tx.commit().await?;
    let duplicates = mapped_count - to_save.len();
    tracing::info!(
        "Finary Crypto import for account {}: {} imported, {} skipped, {duplicates} already held",
        account.id,
        to_save.len(),
        errors.len(),
    );
    Ok(ImportResult {
        imported: to_save.len(),
        skipped: errors.len(),
        errors,
        duplicates,
    })
}

fn cell<'a>(row: &'a [String], name: &str) -> Option<&'a str> {
    let index = HEADER.iter().position(|column| *column == name)?;
    row.get(index)
        .map(|value| java_trim(value))
        .filter(|value| !value.is_empty())
}

fn figure(row: &[String], name: &str) -> Result<Option<Decimal>, String> {
    let raw = cell(row, name);
    match csv::parse_decimal(raw, DecimalStyle::Dot) {
        Ok(Some(value)) if value < Decimal::ZERO => Err(format!("Negative {name}")),
        Ok(value) => Ok(value),
        Err(_) => Err(format!("Invalid {name} '{}'", raw.unwrap_or_default())),
    }
}

/// The crypto amount and ticker of one side of the row.
fn asset(row: &[String], side: &str) -> Result<(Decimal, String), String> {
    let ticker = cell(row, &format!("{side}_currency"))
        .filter(|code| code.len() <= 10 && code.chars().all(|c| c.is_ascii_alphanumeric()))
        .ok_or_else(|| format!("Missing or invalid {side}_currency"))?
        .to_uppercase();
    if crate::sync::simplefin::currency::is_known(&ticker) {
        return Err(format!("{ticker} is money, not a crypto: not supported"));
    }
    let amount = figure(row, &format!("{side}_amount"))?
        .filter(|amount| *amount > Decimal::ZERO)
        .ok_or_else(|| format!("Missing or non-positive {side}_amount"))?;
    let quantity = fit_numeric_20_8(amount)?;
    if quantity.is_zero() {
        return Err(OUT_OF_RANGE.into());
    }
    Ok((quantity, ticker))
}

/// The fee in euros. One in crypto leaves the wallet too, and the file does not say whether the
/// amounts count it: refused unless it is dust below the ledger's scale.
fn fee(row: &[String]) -> Result<Decimal, String> {
    let fee = fit_numeric_20_8(figure(row, "fee_amount")?.unwrap_or_default())?;
    if !fee.is_zero() && cell(row, "fee_currency") != Some("EUR") {
        return Err("Fees in another currency than EUR are not supported".into());
    }
    Ok(fee)
}

fn instant(row: &[String]) -> Result<DateTime<FixedOffset>, String> {
    let raw = cell(row, "date").ok_or("Missing date")?;
    DateTime::parse_from_rfc3339(raw).map_err(|_| format!("Invalid date '{raw}'"))
}

/// What the row did to the account, in euros where the file gives them.
fn map_row(row: &[String], account_id: i64, date: NaiveDate) -> Result<NewTransaction, String> {
    let external_id = cell(row, "external_id").ok_or("Missing external_id")?;
    let fees = fee(row)?;
    let mut tx = NewTransaction::new(account_id, date, "", Decimal::ZERO);
    let (quantity, ticker) = match cell(row, "type") {
        Some("Trade") => {
            let in_euros = |side: &str| cell(row, side) == Some("EUR");
            match (in_euros("sent_currency"), in_euros("received_currency")) {
                (true, false) => {
                    let (quantity, ticker) = asset(row, "received")?;
                    let paid = figure(row, "sent_amount")?.ok_or("Missing sent_amount")?;
                    tx.description = format!("Achat {ticker}");
                    tx.tx_type = Some(TransactionType::Buy);
                    tx.amount = -fit_numeric_20_8(paid.checked_add(fees).ok_or(OUT_OF_RANGE)?)?;
                    tx.price_per_unit = Some(unit_price(paid, quantity)?);
                    (quantity, ticker)
                }
                (false, true) => {
                    let (quantity, ticker) = asset(row, "sent")?;
                    // What reached the account, the fee already taken off the sale price.
                    let net = figure(row, "received_amount")?.ok_or("Missing received_amount")?;
                    let gross = net.checked_add(fees).ok_or(OUT_OF_RANGE)?;
                    tx.description = format!("Vente {ticker}");
                    tx.tx_type = Some(TransactionType::Sell);
                    tx.amount = fit_numeric_20_8(net)?;
                    tx.price_per_unit = Some(unit_price(gross, quantity)?);
                    (quantity, ticker)
                }
                _ => return Err("Only trades against EUR are supported".into()),
            }
        }
        Some("Reward") => {
            let (quantity, ticker) = asset(row, "received")?;
            tx.description = format!("Récompense de staking {ticker}");
            // The value on receipt is taxed as income, then stands as the purchase price.
            tx.tx_type = Some(TransactionType::Buy);
            tx.kind = Some(KIND_REWARD.into());
            if let Some(value) = figure(row, "eur_value")? {
                tx.amount = -fit_numeric_20_8(value.checked_add(fees).ok_or(OUT_OF_RANGE)?)?;
                tx.price_per_unit = Some(unit_price(value, quantity)?);
            }
            (quantity, ticker)
        }
        Some("Withdrawal") => {
            let (quantity, ticker) = asset(row, "sent")?;
            tx.description = format!("Retrait {ticker}");
            tx.tx_type = Some(TransactionType::Withdrawal);
            tx.kind = Some(KIND_CRYPTO_WITHDRAWAL.into());
            (quantity, ticker)
        }
        other => {
            return Err(format!(
                "Unsupported operation '{}'",
                other.unwrap_or_default()
            ));
        }
    };
    tx.ticker = Some(ticker);
    tx.quantity = Some(quantity);
    tx.fees = Some(fees);
    tx.is_manual = true;
    // The bank account that paid holds the spending: here it would count twice.
    tx.budget_neutral = true;
    tx.external_id = Some(format!("finarycrypto_{external_id}"));
    // On-chain, the same movement carries this hash.
    tx.external_transaction_id = cell(row, "transaction_hash").map(str::to_owned);
    Ok(tx)
}

fn unit_price(value: Decimal, quantity: Decimal) -> Result<Decimal, String> {
    fit_numeric_20_8(value.checked_div(quantity).ok_or(OUT_OF_RANGE)?)
}
