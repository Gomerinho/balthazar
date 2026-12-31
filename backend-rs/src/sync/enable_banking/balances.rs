//! fetchBalances without the HTTP: which balance of a session belongs to which account. Some ASPSPs
//! return every sibling's balances under each account uid, so a balance is only taken when the
//! session's account descriptions prove whose it is.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime};
use rust_decimal::Decimal;
use serde::Deserialize;

use super::wire::{first_non_blank, lenient_string, truncate_utf16};
use crate::error::AppError;
use crate::ledger::model::{AccountType, CardNature};
use crate::ledger::sync_error::{JobError, JobResult, SyncError, SyncErrorKind};
use crate::ledger::sync_values::java_trim;
use crate::read_decimal;

const BALANCE_TYPE_PRIORITY: [&str; 5] = ["CLBD", "XPCD", "ITBD", "ITAV", "CLAV"];
/// ISO 20022 balance types that count booked operations only. An available/expected balance
/// (XPCD, ITAV, CLAV, ...) also counts pending operations, so it must never anchor the history
/// reconstruction: every day walked back from it would be off by what was pending then (#1447).
pub const BOOKED_BALANCE_TYPES: [&str; 2] = ["CLBD", "ITBD"];

/// Whether a selected balance type is booked-only (CLBD/ITBD), the only kind safe to anchor on.
pub fn is_booked_balance_type(balance_type: Option<&str>) -> bool {
    balance_type
        .map(java_trim)
        .map(str::to_uppercase)
        .is_some_and(|t| BOOKED_BALANCE_TYPES.contains(&t.as_str()))
}
/// account.name is VARCHAR(100).
const MAX_ACCOUNT_NAME_LENGTH: usize = 100;
/// ISO 20022 cash account type of a card account, as Enable Banking relays it.
const CARD_CASH_ACCOUNT_TYPE: &str = "CARD";
/// ISO 20022 cash account type of a savings account (a passbook, a Wise jar). Observed on
/// 2026-11-25: a Wise jar comes with this type, no IBAN, its name in `details` and its `totalWorth`
/// as the only (`ITAV`) balance, and nothing says whether it is invested.
const SAVINGS_CASH_ACCOUNT_TYPE: &str = "SVGS";
const NO_CURRENCY: &str = "XXX";
/// ISO 20022 balance types that state credit still available, not an amount owed.
const AVAILABLE_BALANCE_TYPES: [&str; 4] = ["ITAV", "CLAV", "OPAV", "FWAV"];

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AccountDetails {
    pub account_id: Option<AccountIdentification>,
    pub name: Option<String>,
    pub details: Option<String>,
    pub product: Option<String>,
    pub currency: Option<String>,
    pub cash_account_type: Option<String>,
    /// Enable Banking's fingerprint of the account identification: the same for every statement
    /// resource of one card, whatever its uid.
    pub identification_hash: Option<String>,
    /// The maximum credit or overdraft allowed on the account.
    pub credit_limit: Option<BalanceAmount>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AccountIdentification {
    pub iban: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BalancesResponse {
    pub balances: Option<Vec<Option<BalanceItem>>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BalanceItem {
    pub name: Option<String>,
    pub balance_amount: Option<BalanceAmount>,
    pub balance_type: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BalanceAmount {
    #[serde(default, deserialize_with = "lenient_string")]
    pub amount: Option<String>,
    pub currency: Option<String>,
}

/// BankConnectorPort.AccountData.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountData {
    pub external_id: String,
    pub name: Option<String>,
    pub iban: Option<String>,
    pub currency: Option<String>,
    /// None when the provider sent no balance that can be trusted: the stored one is then left as
    /// is (a new account starts at zero).
    pub balance: Option<Decimal>,
    /// The ISO 20022 type of the selected balance (CLBD, XPCD, ...): only a booked type
    /// (CLBD/ITBD) may anchor the history reconstruction (#1447).
    pub balance_type: Option<String>,
    /// What the provider says the account is; Checking when it says nothing more precise.
    pub account_type: AccountType,
    /// How a card is debited, when the provider says so; None for any other account.
    pub card_nature: Option<CardNature>,
    /// The name an earlier release would have given this account, when it differs from `name`: a
    /// stored name still equal to it was never chosen by the user and may be replaced.
    pub legacy_name: Option<String>,
    /// Set when the resource is one monthly statement of a deferred-debit card rather than the
    /// card itself (La Banque Postale): one resource, with its own uid, per statement.
    pub statement: Option<CardStatement>,
}

/// One statement of a card the ASPSP publishes statement by statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardStatement {
    /// The same for every statement of the card: Enable Banking's identification hash.
    pub card_key: String,
    /// The day the statement is debited from the current account.
    pub debit_date: NaiveDate,
}

/// Whether one account uid's balances endpoint answers for that account alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    AccountScoped,
    Shared,
    Unknown,
}

impl Scope {
    /// Enable Banking documents the endpoint as account-scoped; Qonto is the reported exception
    /// that returns an organization-wide list for each account uid.
    pub fn of_aspsp(name: Option<&str>) -> Self {
        match first_non_blank(&[name]) {
            None => Self::Unknown,
            Some(n) if n.eq_ignore_ascii_case("Qonto") => Self::Shared,
            Some(_) => Self::AccountScoped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    AccountScoped,
    Description,
    Fallback,
}

/// The account descriptions of the session, case-insensitively counted.
struct Labels {
    claims: HashMap<String, usize>,
    complete: bool,
    scope: Scope,
}

impl Labels {
    fn count(&self, label: &str) -> usize {
        self.claims.get(&label.to_lowercase()).copied().unwrap_or(0)
    }

    fn claimed(&self, label: &str) -> bool {
        self.claims.contains_key(&label.to_lowercase())
    }
}

struct Candidates {
    details: Option<AccountDetails>,
    items: Vec<BalanceItem>,
    selection: Selection,
}

/// The two per-uid reads fetchBalances makes, each at most once (Enable Banking enforces strict
/// daily call limits).
pub(super) trait AccountFetch {
    async fn details(&self, uid: &str) -> JobResult<Option<AccountDetails>>;
    async fn balances(&self, uid: &str) -> JobResult<Option<BalancesResponse>>;
}

fn eq_ignore_case(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

fn label_of(details: Option<&AccountDetails>) -> Option<String> {
    details.and_then(|d| first_non_blank(&[d.details.as_deref()]))
}

fn item_label(item: &BalanceItem) -> &str {
    java_trim(item.name.as_deref().unwrap_or(""))
}

/// A failed balance or account whose answer lacks what every bank sends.
fn unusable(message: impl Into<String>) -> JobError {
    SyncError::uncoded(message)
        .kind(SyncErrorKind::FormatChanged)
        .into()
}

fn skip(uid: &str, failure: JobError, failures: &mut Vec<JobError>) {
    tracing::warn!(
        "Failed to fetch account {} from Enable Banking; skipping it for this sync: {}",
        super::wire::fingerprint(Some(uid)),
        failure
    );
    failures.push(failure);
}

/// Every usable account of the session; one account's failure only skips it, unless none is
/// usable, when the first failure is the answer.
pub(super) async fn resolve<F: AccountFetch>(
    fetch: &F,
    accounts: &[String],
    scope: Scope,
) -> JobResult<Vec<AccountData>> {
    let mut failures = Vec::new();
    let mut details_by_account: Vec<(String, Option<AccountDetails>)> = Vec::new();
    let mut claims: HashMap<String, usize> = HashMap::new();
    for uid in accounts {
        match fetch.details(uid).await {
            Ok(details) => {
                if let Some(label) = label_of(details.as_ref()) {
                    *claims.entry(label.to_lowercase()).or_default() += 1;
                }
                match details_by_account.iter_mut().find(|(id, _)| id == uid) {
                    Some(entry) => entry.1 = details,
                    None => details_by_account.push((uid.clone(), details)),
                }
            }
            Err(e) => skip(uid, e, &mut failures),
        }
    }
    let details_complete = details_by_account.len() == accounts.len()
        && details_by_account.iter().all(|(_, d)| d.is_some());
    let labels = Labels {
        claims,
        complete: details_complete,
        scope,
    };
    let mut candidates_by_account: Vec<(String, Candidates)> = Vec::new();
    for (uid, details) in details_by_account {
        let response = fetch.balances(&uid).await;
        match response.and_then(|r| candidates(&uid, details, r, &labels)) {
            Ok(c) => candidates_by_account.push((uid, c)),
            Err(e) => skip(&uid, e, &mut failures),
        }
    }
    let ownership_complete = details_complete && candidates_by_account.len() == accounts.len();
    let mut fetched = Vec::new();
    for (uid, c) in &candidates_by_account {
        match account_data(uid, c, &candidates_by_account, ownership_complete) {
            Ok(data) => fetched.push(data),
            Err(e) => skip(uid, e, &mut failures),
        }
    }
    if fetched.is_empty() && !failures.is_empty() {
        return Err(failures.swap_remove(0));
    }
    Ok(fetched)
}

fn candidates(
    uid: &str,
    details: Option<AccountDetails>,
    response: Option<BalancesResponse>,
    labels: &Labels,
) -> JobResult<Candidates> {
    let items = response.and_then(|r| r.balances).unwrap_or_default();
    tracing::info!(
        "Fetched {} balances for account {}",
        items.len(),
        super::wire::fingerprint(Some(uid))
    );
    if items.is_empty() {
        return Err(unusable("Enable Banking returned no account balances"));
    }
    let Some(items) = items.into_iter().collect::<Option<Vec<_>>>() else {
        return Err(unusable(
            "Enable Banking returned an invalid account balance",
        ));
    };
    let label = label_of(details.as_ref());
    let matching: Vec<BalanceItem> = items
        .iter()
        .filter(|item| {
            label.as_deref().is_some_and(|l| {
                item.name
                    .as_deref()
                    .is_some_and(|n| eq_ignore_case(l, java_trim(n)))
            })
        })
        .cloned()
        .collect();
    let matched_description = labels.complete
        && label.as_deref().is_some_and(|l| labels.count(l) == 1)
        && !matching.is_empty();
    if matched_description {
        return Ok(Candidates {
            details,
            items: matching,
            selection: Selection::Description,
        });
    }
    // Account-scoped responses may name each balance type rather than the account.
    if labels.scope == Scope::AccountScoped
        && !contains_distinct_sibling_claim(&items, label.as_deref(), labels)
    {
        return Ok(Candidates {
            details,
            items,
            selection: Selection::AccountScoped,
        });
    }
    let items = items
        .into_iter()
        .filter(|item| !labels.claimed(item_label(item)))
        .collect();
    Ok(Candidates {
        details,
        items,
        selection: Selection::Fallback,
    })
}

fn contains_distinct_sibling_claim(
    items: &[BalanceItem],
    own_label: Option<&str>,
    labels: &Labels,
) -> bool {
    let own = java_trim(own_label.unwrap_or(""));
    items
        .iter()
        .map(item_label)
        .any(|candidate| !eq_ignore_case(own, candidate) && labels.claimed(candidate))
}

fn account_data(
    uid: &str,
    c: &Candidates,
    all: &[(String, Candidates)],
    ownership_complete: bool,
) -> JobResult<AccountData> {
    let details = c.details.as_ref();
    // A shared balance list (fallback) cannot say which balance a card owes: imported as before.
    if let Some(details) = details
        && c.selection != Selection::Fallback
        && is_card(details)
    {
        return card_data(uid, details, &c.items);
    }
    let selected = select_balance(uid, c, all, ownership_complete)?;
    let balance = amount_of(uid, selected)?;
    let currency = first_non_blank(&[
        currency_of(selected),
        details.and_then(|d| d.currency.as_deref()),
        Some("EUR"),
    ]);
    Ok(AccountData {
        external_id: uid.to_owned(),
        name: Some(details.map_or_else(|| "Account".to_owned(), account_name)),
        iban: iban_of(details),
        currency,
        balance: Some(balance),
        balance_type: selected.balance_type.clone(),
        account_type: details.map_or(AccountType::Checking, account_type_of),
        card_nature: None,
        legacy_name: None,
        statement: None,
    })
}

/// A card stores what it owes, signed negative, like the BPCE and La Banque Postale cards. An
/// "available" balance (credit left) never says that, and a positive one could only be read with
/// the ASPSP's sign convention: such a card is still returned, so it stays a card and its
/// transactions import, but with no balance, which leaves the stored one untouched.
fn card_data(uid: &str, details: &AccountDetails, items: &[BalanceItem]) -> JobResult<AccountData> {
    let owed: Vec<BalanceItem> = items
        .iter()
        .filter(|item| !is_available_balance(item))
        .cloned()
        .collect();
    // No owed balance, or two of the same rank: no single amount owed, so none is stored.
    let selected = preferred(&owed).ok();
    let balance = match selected {
        Some(item) => Some(amount_of(uid, item)?).filter(|amount| *amount <= Decimal::ZERO),
        None => None,
    };
    if balance.is_none() {
        tracing::warn!(
            "Enable Banking card {} sent no balance readable as an amount owed; its balance is left as is",
            super::wire::fingerprint(Some(uid))
        );
    }
    // ISO 4217 "XXX" (no currency) is what Boursorama declares on its cards.
    let currency = balance
        .and(selected)
        .and_then(|item| real_currency(currency_of(item)))
        .or_else(|| real_currency(details.currency.as_deref()))
        // allowed(invented-currency): euro-area banks leave it out, or send XXX, on their cards
        .unwrap_or_else(|| "EUR".to_owned());
    let account_name = account_name(details);
    let statement = statement_of(details);
    let nature = card_nature_of(details.details.as_deref()).or_else(|| {
        statement
            .as_ref()
            .and_then(|_| card_nature_of_product(details.product.as_deref()))
    });
    // Only a known technical token in `details` (Boursorama: `immediat_debit`) is worth skipping:
    // `name` is then the label the holder sees, e.g. the brand and holder. Elsewhere `details`
    // describes the card better than the holder's name does, so the usual order stays.
    let card_name = if statement.is_some() {
        // `details` carries the holder and the statement date, `name` the holder: the product
        // ("CARTE VISA ... DEBIT DIFF") is what tells the cards apart.
        display_name(&[
            details.product.as_deref(),
            details.name.as_deref(),
            Some("Card"),
        ])
    } else {
        match nature {
            None => account_name.clone(),
            Some(_) => display_name(&[
                details.name.as_deref(),
                details.product.as_deref(),
                Some("Card"),
            ]),
        }
    };
    Ok(AccountData {
        external_id: uid.to_owned(),
        legacy_name: (account_name != card_name).then_some(account_name),
        name: Some(card_name),
        iban: iban_of(Some(details)),
        currency: Some(currency),
        balance,
        balance_type: selected.and_then(|item| item.balance_type.clone()),
        account_type: AccountType::CreditCard,
        card_nature: nature,
        statement,
    })
}

/// A card resource that is one statement: `details` ends with the statement's debit date as an
/// ISO local date-time (La Banque Postale: `HOLDER/NAME-2026-11-30T00:00:00`), and the resource
/// carries an identification hash to tie the statements of one card together. Anything else is
/// the card itself.
fn statement_of(details: &AccountDetails) -> Option<CardStatement> {
    let card_key = first_non_blank(&[details.identification_hash.as_deref()])?;
    let text = java_trim(details.details.as_deref().unwrap_or(""));
    let start = text.len().checked_sub(STATEMENT_DATE_TIME_LENGTH)?;
    let stamp = text.get(start..)?;
    let debit_date = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S")
        .ok()?
        .date();
    Some(CardStatement {
        card_key,
        debit_date,
    })
}

/// `YYYY-MM-DDTHH:MM:SS`.
const STATEMENT_DATE_TIME_LENGTH: usize = 19;

/// The nature a statement card's product names (La Banque Postale: "CARTE VISA PLATINUM DEBIT
/// DIFF", "CARTE VISA 1ER DEBIT DIFFERE"). Only consulted for statement cards: a card published
/// statement by statement is debited later by construction.
fn card_nature_of_product(product: Option<&str>) -> Option<CardNature> {
    let product = java_trim(product.unwrap_or("")).to_uppercase();
    (product.contains("DEBIT DIFF") || product.contains("DÉBIT DIFF"))
        .then_some(CardNature::DeferredDebit)
}

fn is_card(details: &AccountDetails) -> bool {
    has_cash_account_type(details, CARD_CASH_ACCOUNT_TYPE)
}

/// A savings account the provider declares as one; any other cash account stays a current account.
fn account_type_of(details: &AccountDetails) -> AccountType {
    if has_cash_account_type(details, SAVINGS_CASH_ACCOUNT_TYPE) {
        AccountType::Savings
    } else {
        AccountType::Checking
    }
}

fn has_cash_account_type(details: &AccountDetails, code: &str) -> bool {
    eq_ignore_case(
        code,
        java_trim(details.cash_account_type.as_deref().unwrap_or("")),
    )
}

fn is_available_balance(item: &BalanceItem) -> bool {
    let kind = java_trim(item.balance_type.as_deref().unwrap_or("")).to_uppercase();
    AVAILABLE_BALANCE_TYPES.contains(&kind.as_str())
}

fn amount_of(uid: &str, item: &BalanceItem) -> JobResult<Decimal> {
    let amount = item
        .balance_amount
        .as_ref()
        .and_then(|a| a.amount.as_deref())
        // allowed(invented-zero): an empty text is not a number: the next line returns an error
        .unwrap_or_default();
    read_decimal::from_text(java_trim(amount)).ok_or_else(|| {
        JobError::App(AppError::Internal(format!(
            "NumberFormatException: malformed Enable Banking balance amount for account {}",
            super::wire::fingerprint(Some(uid))
        )))
    })
}

fn currency_of(item: &BalanceItem) -> Option<&str> {
    item.balance_amount
        .as_ref()
        .and_then(|a| a.currency.as_deref())
}

/// The first nonblank value, cut to the account name column.
fn display_name(values: &[Option<&str>]) -> String {
    truncate_utf16(
        &first_non_blank(values).unwrap_or_default(),
        MAX_ACCOUNT_NAME_LENGTH,
    )
}

/// First nonblank of `details`, `product`, `name`: the description beats the holder.
fn account_name(details: &AccountDetails) -> String {
    display_name(&[
        details.details.as_deref(),
        details.product.as_deref(),
        details.name.as_deref(),
        Some("Account"),
    ])
}

fn iban_of(details: Option<&AccountDetails>) -> Option<String> {
    details
        .and_then(|d| d.account_id.as_ref())
        .and_then(|a| first_non_blank(&[a.iban.as_deref()]))
}

/// ISO 4217 `XXX` means "no currency" (Boursorama sends it on cards): treat it as absent.
pub(super) fn real_currency(currency: Option<&str>) -> Option<String> {
    first_non_blank(&[currency]).filter(|value| !eq_ignore_case(NO_CURRENCY, value))
}

/// Whether two stored currencies may be one: an account kept with `XXX` can be in any.
pub(super) fn may_share_currency(a: &str, b: &str) -> bool {
    match (real_currency(Some(a)), real_currency(Some(b))) {
        (Some(a), Some(b)) => eq_ignore_case(&a, &b),
        _ => true,
    }
}

/// Only the exact tokens seen on an ASPSP are mapped; a token we don't know leaves the nature
/// unknown.
fn card_nature_of(token: Option<&str>) -> Option<CardNature> {
    match java_trim(token.unwrap_or("")).to_lowercase().as_str() {
        "immediat_debit" => Some(CardNature::ImmediateDebit),
        "delayed_debit" => Some(CardNature::DeferredDebit),
        _ => None,
    }
}

fn select_balance<'a>(
    uid: &str,
    c: &'a Candidates,
    all: &[(String, Candidates)],
    ownership_complete: bool,
) -> JobResult<&'a BalanceItem> {
    if c.selection != Selection::Fallback {
        return preferred_account(uid, c);
    }
    let label = balance_label(&c.items)?;
    // A shared list can have one generic label, so response shape cannot prove ownership.
    let contested = all.iter().any(|(other, oc)| {
        other != uid
            && oc.selection == Selection::Fallback
            && oc
                .items
                .iter()
                .any(|item| eq_ignore_case(label, item_label(item)))
    });
    if !ownership_complete || contested {
        return Err(unusable(
            "Enable Banking returned ambiguous account balances; cannot establish fallback ownership",
        ));
    }
    preferred_account(uid, c)
}

fn preferred_account<'a>(uid: &str, c: &'a Candidates) -> JobResult<&'a BalanceItem> {
    let selected = preferred(&c.items)?;
    let is_zero_clbd = selected.balance_type.as_deref() == Some("CLBD")
        && amount_of(uid, selected)? == Decimal::ZERO;
    // What is available on a card is the credit left, never what it owes.
    if !is_zero_clbd || c.details.as_ref().is_some_and(is_card) {
        return Ok(selected);
    }

    // Some ASPSPs report a placeholder zero closing balance while the single available balance
    // carries the real amount. Only an unambiguous non-zero ITAV reveals it; a genuine zero account
    // and conflicting alternatives keep CLBD.
    let readable = |kind: &'static str| {
        c.items.iter().filter_map(move |item| {
            let amount = amount_of(uid, item).ok()?;
            (item.balance_type.as_deref() == Some(kind)).then_some((item, amount))
        })
    };
    let mut non_zero = readable("ITAV").filter(|(_, amount)| *amount != Decimal::ZERO);
    let (Some((available, amount)), None) = (non_zero.next(), non_zero.next()) else {
        return Ok(selected);
    };
    // Without the placeholder, the usual order decides. What it ranks above ITAV counts no credit:
    // a zero there confirms that the account is empty.
    for kind in ["XPCD", "ITBD"] {
        let mut ranked = readable(kind);
        match (ranked.next(), ranked.next()) {
            (Some((item, _)), None) => return Ok(item),
            (Some(_), Some(_)) => return Ok(selected),
            (None, _) => {}
        }
    }
    if is_whole_overdraft(c.details.as_ref(), amount) {
        return Ok(selected);
    }
    Ok(available)
}

/// Whether `available` is the whole authorised overdraft of an account, which is then empty. Any other
/// amount can be the member's own money: nothing in the answer says whether it counts the overdraft.
fn is_whole_overdraft(details: Option<&AccountDetails>, available: Decimal) -> bool {
    details
        .and_then(|d| d.credit_limit.as_ref()?.amount.as_deref())
        .and_then(|limit| read_decimal::from_text(java_trim(limit)))
        == Some(available)
}

fn balance_label(items: &[BalanceItem]) -> JobResult<&str> {
    let Some(first) = items.first() else {
        return Err(unusable(
            "Enable Banking returned ambiguous account balances; no unclaimed balance remains",
        ));
    };
    let label = item_label(first);
    if items
        .iter()
        .any(|item| !eq_ignore_case(label, item_label(item)))
    {
        return Err(unusable(
            "Enable Banking returned ambiguous account balances; cannot establish account scope",
        ));
    }
    Ok(label)
}

fn priority(item: &BalanceItem) -> usize {
    item.balance_type
        .as_deref()
        .and_then(|t| BALANCE_TYPE_PRIORITY.iter().position(|p| *p == t))
        .unwrap_or(BALANCE_TYPE_PRIORITY.len())
}

fn preferred(items: &[BalanceItem]) -> JobResult<&BalanceItem> {
    let Some(best) = items.iter().map(priority).min() else {
        return Err(unusable("Enable Banking returned no account balances"));
    };
    let mut ranked = items.iter().filter(|item| priority(item) == best);
    let selected = ranked.next().expect("the minimum exists");
    if ranked.next().is_some() {
        return Err(unusable(
            "Enable Banking returned ambiguous account balances; cannot select a balance safely",
        ));
    }
    if selected
        .balance_amount
        .as_ref()
        .and_then(|a| a.amount.as_ref())
        .is_none()
    {
        return Err(unusable(
            "Enable Banking returned an account balance without an amount",
        ));
    }
    Ok(selected)
}
