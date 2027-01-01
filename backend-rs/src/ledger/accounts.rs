//! AccountRepository: account rows, always without the soft-deleted ones unless a query says
//! otherwise. Member scoping is the caller's argument; co-owned reads go through access.rs.

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;

use super::model::{ACCOUNT_COLUMNS, ACCOUNT_RETURNING, Account, AccountType, CardNature};
use crate::db::{DbExec, DbHandle};
use crate::error::{AppError, AppResult};

/// AccountService.getOrThrow: the member's own account, or the 404 "Account not found".
pub async fn get_or_throw<'e>(db: impl DbExec<'e>, id: i64, member_id: i64) -> AppResult<Account> {
    find_by_id_and_member(db, id, member_id)
        .await?
        .ok_or_else(account_not_found)
}

/// The account's type and currency as the write transaction sees them; None once it is gone.
pub async fn type_and_currency<'e>(
    db: impl DbExec<'e>,
    id: i64,
) -> crate::db::Result<Option<(AccountType, String)>> {
    crate::db::query_as(crate::db::sql_any_member!(
        "SELECT type AS type, currency FROM account WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

/// ResourceNotFoundException.account: the same body whichever account was asked for.
pub fn account_not_found() -> AppError {
    AppError::NotFound("Account not found".to_owned())
}

fn select(filter: &str) -> String {
    format!("SELECT {ACCOUNT_COLUMNS} FROM account a WHERE a.deleted_at IS NULL AND {filter}")
}

/// Whoever owns it: the caller decides who may see it (access.rs), or already has.
pub async fn find_by_id<'e>(db: impl DbExec<'e>, id: i64) -> crate::db::Result<Option<Account>> {
    // allowed(any-member): the guards of access.rs read the account here to decide; the others ask for
    // the link of an account already checked
    crate::db::query_as(&select("a.id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn find_by_id_and_member<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> crate::db::Result<Option<Account>> {
    crate::db::query_as(&select("a.id = ?1 AND a.member_id = ?2"))
        .bind(id)
        .bind(member_id)
        .fetch_optional(db)
        .await
}

/// findAllById: the live accounts among ids, in creation order, whoever owns them.
pub async fn find_by_ids<'e>(db: impl DbExec<'e>, ids: &[i64]) -> crate::db::Result<Vec<Account>> {
    // allowed(any-member): the ids of a request go through `assert_readable` right after (history.rs);
    // the others come from the member's own rows and shares, or from a price job, for everyone
    crate::db::query_as(&format!(
        "{} ORDER BY a.created_at, a.id",
        select("a.id IN (SELECT value FROM json_each(?1))")
    ))
    .bind(ids)
    .fetch_all(db)
    .await
}

pub async fn find_by_ids_and_member<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
    member_id: i64,
) -> crate::db::Result<Vec<Account>> {
    crate::db::query_as(&format!(
        "{} ORDER BY a.created_at, a.id",
        select("a.id IN (SELECT value FROM json_each(?1)) AND a.member_id = ?2")
    ))
    .bind(ids)
    .bind(member_id)
    .fetch_all(db)
    .await
}

pub async fn find_all_by_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> crate::db::Result<Vec<Account>> {
    crate::db::query_as(&format!(
        "{} ORDER BY a.created_at, a.id",
        select("a.member_id = ?1")
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// The member's accounts that are not hidden, in creation order.
pub async fn find_visible_by_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> crate::db::Result<Vec<Account>> {
    crate::db::query_as(&format!(
        "{} ORDER BY a.created_at, a.id",
        select("a.member_id = ?1 AND a.hidden = false")
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

pub async fn find_by_external_id_and_member<'e>(
    db: impl DbExec<'e>,
    external_account_id: &str,
    member_id: i64,
) -> crate::db::Result<Option<Account>> {
    crate::db::query_as(&select("a.external_account_id = ?1 AND a.member_id = ?2"))
        .bind(external_account_id)
        .bind(member_id)
        .fetch_optional(db)
        .await
}

/// The first live account carrying any of the given external ids (a source whose stored ids
/// gained a prefix keeps matching its legacy rows by listing both forms).
pub async fn find_by_any_external_id_and_member<'e>(
    db: impl DbExec<'e>,
    external_account_ids: &[String],
    member_id: i64,
) -> crate::db::Result<Option<Account>> {
    crate::db::query_as(&select(
        "a.external_account_id IN (SELECT value FROM json_each(?1)) AND a.member_id = ?2 ORDER BY a.id",
    ))
    .bind(external_account_ids)
    .bind(member_id)
    .fetch_optional(db)
    .await
}

/// Whether a sync must write nothing on the account it found: see [`Account::is_kept_by_hand`].
/// Said in the log, since the bank still lists it and its balance there no longer shows here.
pub fn kept_by_hand(account: &Account, provider: &str) -> bool {
    let kept = account.is_kept_by_hand();
    if kept {
        tracing::info!(
            "{provider} left an account alone: the member keeps it by hand (member={}; account={})",
            account.member_id,
            account.id
        );
    }
    kept
}

pub async fn find_all_by_member_and_provider<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    provider: &str,
) -> crate::db::Result<Vec<Account>> {
    // allowed(provider-label): CIC and Crédit Mutuel share the prefix `cic_`: only the label tells
    // them apart
    crate::db::query_as(&format!(
        "{} ORDER BY a.id",
        select("a.member_id = ?1 AND a.provider = ?2")
    ))
    .bind(member_id)
    .bind(provider)
    .fetch_all(db)
    .await
}

/// The member's accounts whose external id starts with `prefix`, whatever their provider: the
/// member can edit that label, not the external id.
pub async fn find_all_by_member_and_external_id_prefix<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    prefix: &str,
) -> crate::db::Result<Vec<Account>> {
    crate::db::query_as(&format!(
        "{} ORDER BY a.id",
        select("a.member_id = ?1 AND substr(a.external_account_id, 1, length(?2)) = ?2")
    ))
    .bind(member_id)
    .bind(prefix)
    .fetch_all(db)
    .await
}

/// Only the rows that still need cleanup. SQLite stores balances as decimal text, and an empty one
/// can be written `0.00`.
pub(crate) async fn find_nonempty_synced_accounts<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    prefix: &str,
    account_type: AccountType,
) -> crate::db::Result<Vec<Account>> {
    // allowed(any-member): the outer query keeps one member's accounts, the sub-query only theirs
    crate::db::query_as(&format!(
        "{} ORDER BY a.id",
        select(
            "a.member_id = ?1 AND substr(a.external_account_id, 1, length(?2)) = ?2 \
             AND a.type = ?3 AND a.is_manual = false \
             AND (dec_cmp(a.current_balance, '0') <> 0 OR dec_cmp(a.cash_balance, '0') <> 0 \
             OR EXISTS (SELECT 1 FROM account_holding h WHERE h.account_id = a.id))"
        )
    ))
    .bind(member_id)
    .bind(prefix)
    .bind(account_type)
    .fetch_all(db)
    .await
}

/// Accounts the member keeps by hand ([`Account::is_kept_by_hand`]) come last: a conversion keeps the
/// IBAN, which must not hide the account that still stands for the bank's.
const KEPT_BY_HAND_LAST: &str =
    "ORDER BY (CASE WHEN a.is_manual AND a.type IN ('SCPI', 'PEER_LOAN') THEN 1 ELSE 0 END), a.id";

/// The account with that IBAN and currency, one kept by hand only when there is no other.
pub async fn find_by_iban_currency_and_member<'e>(
    db: impl DbExec<'e>,
    iban: &str,
    currency: &str,
    member_id: i64,
) -> crate::db::Result<Option<Account>> {
    crate::db::query_as(&format!(
        "{} {KEPT_BY_HAND_LAST} LIMIT 1",
        select("a.iban = ?1 AND a.currency = ?2 AND a.member_id = ?3")
    ))
    .bind(iban)
    .bind(currency)
    .bind(member_id)
    .fetch_optional(db)
    .await
}

pub async fn exists_by_iban_currency_and_member_other_than<'e>(
    db: impl DbExec<'e>,
    iban: &str,
    currency: &str,
    member_id: i64,
    id: i64,
) -> crate::db::Result<bool> {
    crate::db::query_scalar(
        crate::db::sql!("SELECT EXISTS(SELECT 1 FROM account WHERE deleted_at IS NULL AND iban = ?1 AND currency = ?2 \
         AND member_id = ?3 AND id <> ?4)"),
    )
    .bind(iban)
    .bind(currency)
    .bind(member_id)
    .bind(id)
    .fetch_one(db)
    .await
}

/// The first account with that IBAN at one of `providers`, one kept by hand only when there is no
/// other.
pub async fn find_first_by_iban_member_and_providers<'e>(
    db: impl DbExec<'e>,
    iban: &str,
    member_id: i64,
    providers: &[&str],
) -> crate::db::Result<Option<Account>> {
    // allowed(provider-label): the IBAN chooses the account; the label only says it is not another
    // bank's
    crate::db::query_as(&format!(
        "{} {KEPT_BY_HAND_LAST} LIMIT 1",
        select(
            "a.iban = ?1 AND a.member_id = ?2 AND a.provider IN (SELECT value FROM json_each(?3))"
        )
    ))
    .bind(iban)
    .bind(member_id)
    .bind(providers)
    .fetch_optional(db)
    .await
}

/// Whether the member deleted an account with this external id: a sync must not resurrect it.
pub async fn exists_soft_deleted_by_external_id<'e>(
    db: impl DbExec<'e>,
    external_account_id: &str,
    member_id: i64,
) -> crate::db::Result<bool> {
    crate::db::query_scalar(crate::db::sql!(
        "SELECT EXISTS(SELECT 1 FROM account WHERE external_account_id = ?1 AND member_id = ?2 \
         AND deleted_at IS NOT NULL)"
    ))
    .bind(external_account_id)
    .bind(member_id)
    .fetch_one(db)
    .await
}

/// Whether the member deleted an account carrying any of the given external ids.
pub async fn exists_soft_deleted_by_any_external_id<'e>(
    db: impl DbExec<'e>,
    external_account_ids: &[String],
    member_id: i64,
) -> crate::db::Result<bool> {
    crate::db::query_scalar(
        crate::db::sql!("SELECT EXISTS(SELECT 1 FROM account WHERE external_account_id IN (SELECT value FROM json_each(?1)) AND member_id = ?2 \
         AND deleted_at IS NOT NULL)"),
    )
    .bind(external_account_ids)
    .bind(member_id)
    .fetch_one(db)
    .await
}

/// The external id and name of each of the member's soft-deleted accounts whose external id
/// starts with `prefix` (whatever their provider, like `exists_soft_deleted_by_external_id`).
pub async fn soft_deleted_external_ids<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    prefix: &str,
) -> crate::db::Result<Vec<(String, String)>> {
    crate::db::query_as(crate::db::sql!(
        "SELECT external_account_id, name FROM account WHERE member_id = ?1 \
         AND substr(external_account_id, 1, length(?2)) = ?2 \
         AND deleted_at IS NOT NULL AND external_account_id IS NOT NULL"
    ))
    .bind(member_id)
    .bind(prefix)
    .fetch_all(db)
    .await
}

/// Whether a soft-deleted account of the member matches the IBAN, and the currency and the
/// providers when given.
pub async fn exists_soft_deleted_by_iban<'e>(
    db: impl DbExec<'e>,
    iban: &str,
    member_id: i64,
    currency: Option<&str>,
    providers: Option<&[&str]>,
) -> crate::db::Result<bool> {
    // allowed(provider-label): the IBAN chooses the account; the label only says it is not another
    // bank's
    crate::db::query_scalar(crate::db::sql!(
        "SELECT EXISTS(SELECT 1 FROM account WHERE iban = ?1 AND member_id = ?2 \
         AND (?3 IS NULL OR currency = ?3) AND (?4 IS NULL OR provider IN (SELECT value FROM json_each(?4))) \
         AND deleted_at IS NOT NULL)"
    ))
    .bind(iban)
    .bind(member_id)
    .bind(currency)
    .bind(providers)
    .fetch_one(db)
    .await
}

/// Revolut wallets (not their pockets) of the member.
pub async fn find_revolut_wallets<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> crate::db::Result<Vec<Account>> {
    // allowed(provider-label): rows older than the prefix carry only the label; the prefix finds the
    // renamed ones
    crate::db::query_as(&format!(
        "{} ORDER BY a.id",
        select(
            "a.member_id = ?1 AND a.parent_account_id IS NULL \
             AND (a.provider = 'Revolut' OR substr(a.external_account_id, 1, length(?2)) = ?2)"
        )
    ))
    .bind(member_id)
    .bind(crate::ledger::providers::REVOLUT_ID_PREFIX)
    .fetch_all(db)
    .await
}

/// Minimal projection of a soft-deleted account row (`deleted_at` is a naive local timestamp).
#[derive(Debug, Clone, PartialEq, crate::db::DbFromRow)]
pub struct DeletedAccountRow {
    pub id: i64,
    pub name: String,
    #[db(rename = "type")]
    pub account_type: AccountType,
    pub provider: Option<String>,
    pub institution_name: Option<String>,
    pub currency: String,
    pub current_balance: Decimal,
    pub external_account_id: Option<String>,
    pub iban: Option<String>,
    pub is_manual: bool,
    pub deleted_at: NaiveDateTime,
}

const DELETED_ACCOUNT_COLUMNS: &str = "a.id, a.name, a.type AS type, a.provider, \
    a.institution_name, a.currency, a.current_balance, a.external_account_id, a.iban, a.is_manual, \
    a.deleted_at";

/// The member's own soft-deleted accounts, most recently deleted first.
pub async fn find_soft_deleted_by_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> crate::db::Result<Vec<DeletedAccountRow>> {
    crate::db::query_as(&format!(
        "SELECT {DELETED_ACCOUNT_COLUMNS} FROM account a \
         WHERE a.member_id = ?1 AND a.deleted_at IS NOT NULL \
         ORDER BY a.deleted_at DESC, a.id DESC"
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// One soft-deleted account owned by the member, or `None` if unknown, live, or owned by another.
pub async fn find_soft_deleted_by_id_and_member<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> crate::db::Result<Option<DeletedAccountRow>> {
    crate::db::query_as(&format!(
        "SELECT {DELETED_ACCOUNT_COLUMNS} FROM account a \
         WHERE a.id = ?1 AND a.member_id = ?2 AND a.deleted_at IS NOT NULL"
    ))
    .bind(id)
    .bind(member_id)
    .fetch_optional(db)
    .await
}

/// Whether another live account of the member already carries this `external_account_id`.
pub async fn exists_live_by_external_id_other_than<'e>(
    db: impl DbExec<'e>,
    external_account_id: &str,
    member_id: i64,
    id: i64,
) -> crate::db::Result<bool> {
    crate::db::query_scalar(crate::db::sql!(
        "SELECT EXISTS(SELECT 1 FROM account WHERE deleted_at IS NULL AND external_account_id = ?1 \
         AND member_id = ?2 AND id <> ?3)"
    ))
    .bind(external_account_id)
    .bind(member_id)
    .bind(id)
    .fetch_one(db)
    .await
}

/// Undeletes one owned soft-deleted account by id, stamping `updated_at`.
pub async fn restore_soft_deleted_by_id<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
    now: DateTime<Utc>,
) -> crate::db::Result<u64> {
    crate::db::query(crate::db::sql!(
        "UPDATE account SET deleted_at = NULL, updated_at = ?3 \
         WHERE id = ?1 AND member_id = ?2 AND deleted_at IS NOT NULL"
    ))
    .bind(id)
    .bind(member_id)
    .bind(now)
    .execute(db)
    .await
}

/// Undeletes soft-deleted accounts of the provider for the member, except those whose
/// `external_account_id` matches `exclude`.
pub async fn restore_soft_deleted_by_provider_excluding<F>(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    provider: &str,
    mut exclude: F,
) -> crate::db::Result<u64>
where
    F: FnMut(&str) -> bool,
{
    // allowed(provider-label): an account imported from a CSV file has the same prefix; at worst a
    // renamed one stays deleted
    let candidates: Vec<(i64, Option<String>)> = crate::db::query_as(crate::db::sql!(
        "SELECT id, external_account_id FROM account \
         WHERE member_id = ?1 AND provider = ?2 AND deleted_at IS NOT NULL"
    ))
    .bind(member_id)
    .bind(provider)
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<i64> = candidates
        .into_iter()
        .filter(|(_, ext_id)| !ext_id.as_deref().is_some_and(&mut exclude))
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        return Ok(0);
    }
    crate::db::query(crate::db::sql!(
        "UPDATE account SET deleted_at = NULL \
         WHERE id IN (SELECT value FROM json_each(?1)) AND member_id = ?2 AND deleted_at IS NOT NULL"
    ))
    .bind(ids.as_slice())
    .bind(member_id)
    .execute(&mut *conn)
    .await
}

/// Undeletes the one Revolut account matching the external id, or the IBAN and currency.
pub async fn restore_soft_deleted_revolut_account<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    external_account_ids: &[String],
    iban: Option<&str>,
    currency: &str,
) -> crate::db::Result<u64> {
    // Source identity is the revolut_ id prefix, never the user-editable provider label (#1447):
    // a relabeled account must still restore. Accounts the member keeps by hand stay deleted.
    // allowed(provider-label): rows older than the prefix carry only the label; the prefix finds the
    // renamed ones
    crate::db::query(crate::db::sql!(
        "UPDATE account SET deleted_at = NULL WHERE member_id = ?1 AND deleted_at IS NOT NULL \
         AND (provider = 'Revolut' OR substr(external_account_id, 1, length(?5)) = ?5) \
         AND NOT (is_manual AND type IN ('SCPI', 'PEER_LOAN')) \
         AND (external_account_id IN (SELECT value FROM json_each(?2)) OR (?3 IS NOT NULL AND iban = ?3 \
         AND currency = ?4))"
    ))
    .bind(member_id)
    .bind(external_account_ids)
    .bind(iban)
    .bind(currency)
    .bind(crate::ledger::providers::REVOLUT_ID_PREFIX)
    .execute(db)
    .await
}

/// Distinct non-blank account tickers of live accounts of the type, or of every other type.
pub async fn distinct_tickers_by_type<'e>(
    db: impl DbExec<'e>,
    account_type: AccountType,
    exclude: bool,
) -> crate::db::Result<Vec<String>> {
    let op = if exclude { "<>" } else { "=" };
    // allowed(any-member): the price jobs quote the lines of every member
    crate::db::query_scalar(&format!(
        "SELECT DISTINCT ticker FROM account WHERE ticker IS NOT NULL AND length(trim(ticker)) > 0 \
         AND deleted_at IS NULL AND type {op} ?1 ORDER BY ticker"
    ))
    .bind(account_type)
    .fetch_all(db)
    .await
}

/// The columns of a new account; the builder defaults are Java's (EUR, manual, #6366f1).
#[derive(Debug, Clone, PartialEq)]
pub struct NewAccount {
    pub member_id: i64,
    pub name: String,
    pub account_type: AccountType,
    pub provider: Option<String>,
    pub currency: String,
    pub current_balance: Decimal,
    pub balance_stale: bool,
    pub cash_balance: Option<Decimal>,
    pub cash_synced_at: Option<DateTime<Utc>>,
    pub cash_sync_failures: i32,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub external_account_id: Option<String>,
    pub is_manual: bool,
    pub color: String,
    pub iban: Option<String>,
    pub ticker: Option<String>,
    pub logo_url: Option<String>,
    pub logo_key: Option<String>,
    pub institution_name: Option<String>,
    pub institution_domain: Option<String>,
    pub requisition_id: Option<i64>,
    pub parent_account_id: Option<i64>,
    pub card_nature: Option<CardNature>,
    pub opened_at: Option<NaiveDate>,
}

impl NewAccount {
    pub fn new(member_id: i64, name: impl Into<String>, account_type: AccountType) -> Self {
        Self {
            member_id,
            name: name.into(),
            account_type,
            provider: None,
            currency: "EUR".to_owned(),
            current_balance: Decimal::ZERO,
            balance_stale: false,
            cash_balance: None,
            cash_synced_at: None,
            cash_sync_failures: 0,
            last_synced_at: None,
            external_account_id: None,
            is_manual: true,
            color: "#6366f1".to_owned(),
            iban: None,
            ticker: None,
            logo_url: None,
            logo_key: None,
            institution_name: None,
            institution_domain: None,
            requisition_id: None,
            parent_account_id: None,
            card_nature: None,
            opened_at: None,
        }
    }
}

pub async fn insert<'e>(
    db: impl DbExec<'e>,
    account: &NewAccount,
    now: DateTime<Utc>,
) -> crate::db::Result<Account> {
    crate::db::query_as(&format!(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, balance_stale, cash_balance, \
         cash_synced_at, cash_sync_failures, last_synced_at, external_account_id, is_manual, color, iban, ticker, logo_url, logo_key, institution_name, \
         institution_domain, requisition_id, parent_account_id, card_nature, opened_at, hidden, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, \
         ?20, ?21, ?22, ?23, ?24, false, ?25, ?25) RETURNING {ACCOUNT_RETURNING}"
    ))
    .bind(account.member_id)
    .bind(&account.name)
    .bind(account.account_type)
    .bind(&account.provider)
    .bind(&account.currency)
    .bind(account.current_balance)
    .bind(account.balance_stale)
    .bind(account.cash_balance)
    .bind(account.cash_synced_at)
    .bind(account.cash_sync_failures)
    .bind(account.last_synced_at)
    .bind(&account.external_account_id)
    .bind(account.is_manual)
    .bind(&account.color)
    .bind(&account.iban)
    .bind(&account.ticker)
    .bind(&account.logo_url)
    .bind(&account.logo_key)
    .bind(&account.institution_name)
    .bind(&account.institution_domain)
    .bind(account.requisition_id)
    .bind(account.parent_account_id)
    .bind(account.card_nature)
    .bind(account.opened_at)
    .bind(now)
    .fetch_one(db)
    .await
}

/// Writes every mutable column of the row back (JPA save of a loaded entity), stamping updated_at.
pub async fn update<'e>(
    db: impl DbExec<'e>,
    account: &Account,
    now: DateTime<Utc>,
) -> crate::db::Result<Account> {
    crate::db::query_as(&format!(
        "UPDATE account SET name = ?3, type = ?4, provider = ?5, \
         currency = ?6, current_balance = ?7, balance_stale = ?8, cash_balance = ?9, cash_synced_at = ?10, cash_sync_failures = ?11, last_synced_at = ?12, payment_due_amount = ?13, \
         payment_due_date = ?14, card_nature = ?15, reward_points = ?16, external_account_id = ?17, is_manual = ?18, \
         color = ?19, iban = ?20, ticker = ?21, logo_url = ?22, logo_key = ?23, institution_name = ?24, \
         institution_domain = ?25, requisition_id = ?26, opened_at = ?27, provider_invested_eur = ?28, \
         provider_paid_in_eur = ?29, scheduled_payment_eur = ?30, scheduled_payment_cadence = ?31, deleted_at = ?32, \
         parent_account_id = ?33, hidden = ?34, tracked_isin = ?35, updated_at = ?36 \
         WHERE id = ?1 AND member_id = ?2 RETURNING {ACCOUNT_RETURNING}"
    ))
    .bind(account.id)
    .bind(account.member_id)
    .bind(&account.name)
    .bind(account.account_type)
    .bind(&account.provider)
    .bind(&account.currency)
    .bind(account.current_balance)
    .bind(account.balance_stale)
    .bind(account.cash_balance)
    .bind(account.cash_synced_at)
    .bind(account.cash_sync_failures)
    .bind(account.last_synced_at)
    .bind(account.payment_due_amount)
    .bind(account.payment_due_date)
    .bind(account.card_nature)
    .bind(account.reward_points)
    .bind(&account.external_account_id)
    .bind(account.is_manual)
    .bind(&account.color)
    .bind(&account.iban)
    .bind(&account.ticker)
    .bind(&account.logo_url)
    .bind(&account.logo_key)
    .bind(&account.institution_name)
    .bind(&account.institution_domain)
    .bind(account.requisition_id)
    .bind(account.opened_at)
    .bind(account.provider_invested_eur)
    .bind(account.provider_paid_in_eur)
    .bind(account.scheduled_payment_eur)
    .bind(account.scheduled_payment_cadence)
    .bind(account.deleted_at)
    .bind(account.parent_account_id)
    .bind(account.hidden)
    .bind(&account.tracked_isin)
    .bind(now)
    .fetch_one(db)
    .await
}

/// Sets the balance and the sync instant only, the write every sync ends with.
pub async fn set_balance<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    balance: Decimal,
    synced_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> crate::db::Result<()> {
    crate::db::query(
        crate::db::sql_any_member!("UPDATE account SET current_balance = ?2, balance_stale = 0, cash_sync_failures = 0, last_synced_at = COALESCE(?3, last_synced_at), updated_at = ?4 \
         WHERE id = ?1"),
    )
    .bind(account_id)
    .bind(balance)
    .bind(synced_at)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}
