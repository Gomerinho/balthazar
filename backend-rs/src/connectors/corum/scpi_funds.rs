//! The SCPI code the CORUM and Sofidy connectors share: how two fund names are told apart, and closing the
//! positions of the funds a provider no longer lists. What a sync lists is reconciled by
//! `wealth::scpi::reconciler`. Every write runs in the caller's sync transaction.

use std::collections::HashSet;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use rust_decimal::Decimal;

use crate::db::{self, DbExec, DbFromRow, DbHandle};
use crate::error::{AppError, AppResult};
use crate::ledger::accounts;
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::ledger::merchants::match_key;
use crate::ledger::model::{ACCOUNT_COLUMNS, Account, AccountType};
use crate::wealth::scpi::Provider;

const MONEY_SCALE: u32 = 8;
const PRICE_INCOMPLETE: &str = "PRICE_INCOMPLETE";

static NON_ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^a-z0-9]+").expect("regex"));

/// Case, accents and punctuation do not tell two fund names apart ("Corum XL", "CORUM-XL");
/// nothing looser does, a fuzzy match being how a phantom link happens.
pub fn normalize(value: &str) -> String {
    let folded: String = value
        .chars()
        .map(|c| {
            let key = match_key(&c.to_string());
            if key.is_empty() { c.to_string() } else { key }
        })
        .collect();
    NON_ALNUM
        .replace_all(&folded.to_lowercase(), " ")
        .trim()
        .to_owned()
}

#[derive(Debug, Clone, DbFromRow)]
struct Position {
    id: i64,
    account_id: i64,
    management_company: Option<String>,
    share_count: Decimal,
    subscription_price_eur: Option<Decimal>,
    withdrawal_price_eur: Option<Decimal>,
    corum_fund_code: Option<String>,
    sofidy_fund_code: Option<String>,
    louve_fund_code: Option<String>,
    valuation_status: String,
}

const POSITION_COLUMNS: &str = "p.id, p.account_id, p.management_company, p.share_count, \
    p.subscription_price_eur, p.withdrawal_price_eur, p.corum_fund_code, p.sofidy_fund_code, p.louve_fund_code, \
    p.valuation_status";

impl Position {
    fn fund_code(&self, provider: Provider) -> Option<&str> {
        match provider {
            Provider::Corum => self.corum_fund_code.as_deref(),
            Provider::Sofidy => self.sofidy_fund_code.as_deref(),
            Provider::Louve => self.louve_fund_code.as_deref(),
        }
    }
}

/// findByAccountMemberIdAnd<Provider>FundCodeIsNotNull: the account owner's live accounts.
async fn linked_positions(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    provider: Provider,
) -> db::Result<Vec<Position>> {
    let column = provider.fund_code_column();
    db::query_as(&format!(
        "SELECT {POSITION_COLUMNS} FROM scpi_position p JOIN account a ON a.id = p.account_id \
         WHERE a.member_id = ?1 AND a.deleted_at IS NULL AND a.type = 'SCPI' \
         AND p.{column} IS NOT NULL ORDER BY p.id"
    ))
    .bind(member_id)
    .fetch_all(&mut *conn)
    .await
}

/// The position's account, the member's own.
async fn account_of<'e>(
    db: impl DbExec<'e>,
    position: &Position,
    member_id: i64,
) -> AppResult<Account> {
    db::query_as::<Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM account a WHERE a.id = ?1 AND a.member_id = ?2"
    ))
    .bind(position.account_id)
    .bind(member_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::internal("SCPI position without its account"))
}

async fn save_position<'e>(
    db: impl DbExec<'e>,
    position: &Position,
    now: DateTime<Utc>,
) -> db::Result<()> {
    db::query(
        db::sql_any_member!("UPDATE scpi_position SET management_company = ?2, share_count = ?3, subscription_price_eur = ?4, \
         withdrawal_price_eur = ?5, corum_fund_code = ?6, sofidy_fund_code = ?7, valuation_status = ?8, \
         updated_at = ?9 WHERE id = ?1"),
    )
    .bind(position.id)
    .bind(&position.management_company)
    .bind(position.share_count)
    .bind(position.subscription_price_eur)
    .bind(position.withdrawal_price_eur)
    .bind(&position.corum_fund_code)
    .bind(&position.sofidy_fund_code)
    .bind(&position.valuation_status)
    .bind(now)
    .execute(db)
    .await
    .map(|_| ())
}

/// ScpiPositionService.withdrawalValue: None when the price is absent; zero shares is worth zero
/// whatever is quoted, so a sold position never keeps its last balance.
fn withdrawal_value(share_count: Decimal, withdrawal_price: Option<Decimal>) -> Option<Decimal> {
    if share_count.is_zero() {
        return Some(set_scale(Decimal::ZERO, MONEY_SCALE, HALF_UP));
    }
    withdrawal_price.map(|price| set_scale(share_count * price, MONEY_SCALE, HALF_UP))
}

/// ScpiPositionService.applySyncedPosition: the balance is the withdrawal value and nothing else,
/// since entry fees sit between it and the subscription price.
async fn apply_synced_position(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    position: &mut Position,
    share_count: Decimal,
    subscription_price: Option<Decimal>,
    withdrawal_price: Option<Decimal>,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut account = account_of(&mut *conn, position, member_id).await?;
    if account.account_type != AccountType::Scpi {
        // The fund link is data, and data can be wrong: no share balance on another asset type.
        return Err(AppError::internal("Account is not a SCPI account"));
    }
    account.currency = "EUR".to_owned();
    position.share_count = share_count;
    if subscription_price.is_some() {
        position.subscription_price_eur = subscription_price;
    }
    position.withdrawal_price_eur = withdrawal_price;
    match withdrawal_value(share_count, withdrawal_price) {
        None => position.valuation_status = PRICE_INCOMPLETE.to_owned(),
        Some(value) => {
            position.valuation_status = "OK".to_owned();
            account.current_balance = value;
            account.cash_balance = Some(Decimal::ZERO);
        }
    }
    save_position(&mut *conn, position, now).await?;
    accounts::update(&mut *conn, &account, now).await?;
    Ok(())
}

/// SofidySyncService.reconcileSoldFunds: every position linked to a fund of `provider` that `listed` lacks
/// is closed at zero shares, its account kept; how many were closed. In the sync's own transaction.
pub async fn close_unlisted(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    provider: Provider,
    listed: &HashSet<String>,
    now: DateTime<Utc>,
) -> AppResult<usize> {
    let mut closed = 0;
    for mut position in linked_positions(conn, member_id, provider).await? {
        let Some(code) = position.fund_code(provider).map(str::to_owned) else {
            continue;
        };
        if listed.contains(&code) {
            continue;
        }
        tracing::info!(
            "{} no longer lists a linked fund, closing the position (member={member_id}; fund={code})",
            provider.display_name()
        );
        let price = position.withdrawal_price_eur;
        apply_synced_position(
            conn,
            member_id,
            &mut position,
            Decimal::ZERO,
            None,
            price,
            now,
        )
        .await?;
        closed += 1;
    }
    Ok(closed)
}
