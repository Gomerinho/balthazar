//! The holdings read model (AccountService.getHoldings / toHoldingResponse) and the two edits
//! a member makes on a line: its quantity and buy-in, or its removal.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use crate::db::DbHandle;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::query::Params;
use super::scale::column;
use crate::AppState;
use crate::accounts::instrument_logo::{self, LogoUrls};
use crate::auth::Auth;
use crate::db::{self, DbExec};
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Json, Path, Validate};
use crate::http::routes::Routes;
use crate::ledger::display_name::display_name_of;
use crate::ledger::holding_compute::{held_since, received_average};
use crate::ledger::model::{
    Account, AccountHolding, AccountType, HOLDING_COLUMNS, HoldingDraft, Transaction, WealthTier,
};
use crate::ledger::price_alias;
use crate::ledger::prices::{PriceRead, Quote};
use crate::ledger::sync_values::java_is_blank;
use crate::ledger::{accounts, holdings, providers, transactions, valuation};
use crate::market::coingecko::CoinGecko;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/accounts/holdings", list_batch)
        .get("/api/accounts/{id}/holdings", list)
        .put("/api/accounts/{id}/holdings/{ticker}", update)
        .delete("/api/accounts/{id}/holdings/{ticker}", remove);
}

/// HoldingResponse.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingResponse {
    pub ticker: String,
    /// The line's ISIN on a non-crypto account: its price history is recorded under it (#702).
    pub isin: Option<String>,
    pub name: Option<String>,
    /// The image to show beside the ticker, or null when the asset has no known logo. A crypto
    /// mark is a CoinGecko URL; a share or fund mark is Picsou's own /api/instrument-logos
    /// endpoint, present once the background lookup stored one. A null is a normal answer, not a
    /// failure.
    pub logo_url: Option<String>,
    /// The same mark drawn for a dark background, when the source has a distinct one.
    pub logo_url_dark: Option<String>,
    #[serde(with = "crate::accounts::jdecimal")]
    pub quantity: Decimal,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub average_buy_in: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_price: Option<Decimal>,
    pub quote_currency: Option<String>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_value_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub cost_basis_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_percent: Option<Decimal>,
    /// The day the line was first bought, which its gain counts from; null when the recorded trades
    /// do not add up to the shares held.
    pub held_since: Option<NaiveDate>,
    /// The average price comes from what a wallet received, each receipt at its day's price: every
    /// sync works it out again, so there is nothing to edit.
    pub cost_from_receipts: bool,
    pub price_updated_at: Option<DateTime<Utc>>,
    /// The day the EUR price is for, and whether it is a recorded price rather than a live quote.
    /// Set by the backend when the price provider could not be reached; the value is still shown,
    /// marked, instead of leaving the line blank.
    pub price_as_of: Option<NaiveDate>,
    pub price_stale: bool,
    /// The wealth tier the provider's own classification implies (a CORUM Life real-estate fund
    /// line → REAL_ESTATE), or null when it implies none. A member override still wins.
    pub provider_wealth_tier: Option<WealthTier>,
    /// The stored name, when `name` is a readable form of it: what a form writes back.
    pub registered_name: Option<String>,
}

/// What an account's rows say of its lines, by ticker.
#[derive(Default)]
struct LineHistory {
    since: HashMap<String, NaiveDate>,
    received: HashMap<String, Decimal>,
}

impl LineHistory {
    fn of(moves: &[Transaction], lines: &[AccountHolding]) -> Self {
        Self {
            since: held_since(moves, lines),
            received: received_average(moves, lines),
        }
    }
}

/// HoldingRequest.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingRequest {
    quantity: Option<Decimal>,
    average_buy_in: Option<Decimal>,
}

impl Validate for HoldingRequest {
    fn validate(&self, errors: &mut Errors) {
        errors.not_null("quantity", self.quantity.as_ref());
        if let (Some(quantity), Some(buy_in)) = (self.quantity, self.average_buy_in)
            && quantity.checked_mul(buy_in).is_none()
        {
            let message = errors.default_message(
                "numeric value out of bounds",
                "valeur numérique hors limites",
            );
            errors.add("averageBuyIn", message);
        }
    }
}

/// The valued lines of an account the caller has already authorised for reading.
pub async fn holdings_of(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &CoinGecko,
    account: &Account,
    today: NaiveDate,
) -> db::Result<Vec<HoldingResponse>> {
    let lines = by_price_desc(&mut *conn, account.id).await?;
    let quotes = valuation::quotes_for(prices, account, &lines, today).await;
    let logos = logos_for(&mut *conn, crypto_logos, account, &lines).await?;
    let coins = coin_names_for(&mut *conn, account, &lines).await?;
    let moves = transactions::find_security_moves(&mut *conn, &[account.id]).await?;
    let history = LineHistory::of(&moves, &lines);
    Ok(lines
        .iter()
        .map(|h| to_response(account, h, &quotes, &logos, &coins, &history))
        .collect())
}

/// getHoldings: the lines of an account the member owns (a co-owner gets the 404, as in Java).
pub async fn owned_holdings(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &CoinGecko,
    account_id: i64,
    member_id: i64,
    today: NaiveDate,
) -> AppResult<Vec<HoldingResponse>> {
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    Ok(holdings_of(conn, prices, crypto_logos, &account, today).await?)
}

/// Batched `owned_holdings` across several accounts owned by `member_id`.
/// Returns 404 if any requested account does not exist, is soft-deleted, or is not owned by
/// `member_id` (same owner-only rule as `GET /api/accounts/{id}/holdings`).
pub async fn owned_holdings_batch(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    crypto_logos: &CoinGecko,
    account_ids: &[i64],
    member_id: i64,
    today: NaiveDate,
) -> AppResult<HashMap<i64, Vec<HoldingResponse>>> {
    let requested: BTreeSet<i64> = account_ids.iter().copied().collect();
    if requested.is_empty() {
        return Ok(HashMap::new());
    }
    let unique_ids: Vec<i64> = requested.iter().copied().collect();
    let accounts_list =
        accounts::find_by_ids_and_member(&mut *conn, &unique_ids, member_id).await?;
    if accounts_list.len() != requested.len() {
        return Err(accounts::account_not_found());
    }

    let lines_by_account = by_price_desc_for_accounts(&mut *conn, &unique_ids).await?;
    let moves = transactions::find_security_moves(&mut *conn, &unique_ids).await?;
    let moves_by_account: HashMap<i64, &[Transaction]> = moves
        .chunk_by(|a, b| a.account_id == b.account_id)
        .map(|rows| (rows[0].account_id, rows))
        .collect();

    let mut non_crypto_isins = BTreeSet::new();
    let mut non_crypto_tickers = BTreeSet::new();
    let mut crypto_tickers = BTreeSet::new();
    let mut non_crypto_logo_tickers = BTreeSet::new();
    let mut crypto_logo_tickers = BTreeSet::new();

    for account in &accounts_list {
        let Some(lines) = lines_by_account.get(&account.id) else {
            continue;
        };
        let is_crypto = account.account_type == AccountType::Crypto;
        if is_crypto {
            crypto_logo_tickers.extend(valuation::tickers_of(lines));
        } else {
            non_crypto_logo_tickers.extend(valuation::tickers_of(lines));
        }
        if providers::is_never_market_priced(account) {
            continue;
        }
        for h in lines {
            match (is_crypto, &h.isin) {
                (false, Some(isin)) => {
                    non_crypto_isins.insert(isin.clone());
                }
                (true, _) if !java_is_blank(&h.ticker) => {
                    crypto_tickers.insert(h.ticker.to_uppercase());
                }
                (false, None) if !java_is_blank(&h.ticker) => {
                    non_crypto_tickers.insert(h.ticker.to_uppercase());
                }
                _ => {}
            }
        }
    }

    let coins = coin_names(&mut *conn, &crypto_logo_tickers).await?;
    let non_crypto_logos = if non_crypto_logo_tickers.is_empty() {
        HashMap::new()
    } else {
        let followed = price_alias::aliases_of(&mut *conn, member_id).await?;
        instrument_logo::stored_urls_following(&mut *conn, &non_crypto_logo_tickers, &followed)
            .await?
    };

    // A line with an ISIN on a non-crypto account is priced by its ISIN only, never by its
    // ticker (#706): mirrors `valuation::quotes_for`.
    let (isin_quotes, mut non_crypto_quotes, crypto_quotes, crypto_logos_raw) = tokio::join!(
        async {
            if non_crypto_isins.is_empty() {
                HashMap::new()
            } else {
                prices.isin_quotes(&non_crypto_isins, today).await
            }
        },
        async {
            if non_crypto_tickers.is_empty() {
                HashMap::new()
            } else {
                prices.quotes(&non_crypto_tickers, false, today).await
            }
        },
        async {
            if crypto_tickers.is_empty() {
                HashMap::new()
            } else {
                prices.quotes(&crypto_tickers, true, today).await
            }
        },
        async {
            if crypto_logo_tickers.is_empty() {
                HashMap::new()
            } else {
                crypto_logos.logo_urls(&crypto_logo_tickers).await
            }
        },
    );
    non_crypto_quotes.extend(isin_quotes);

    let crypto_logos_map: HashMap<String, LogoUrls> = crypto_logos_raw
        .into_iter()
        .map(|(ticker, url)| {
            (
                ticker,
                LogoUrls {
                    light: Some(url),
                    dark: None,
                },
            )
        })
        .collect();
    let empty_quotes = HashMap::new();

    let mut result = HashMap::with_capacity(accounts_list.len());
    for account in &accounts_list {
        let lines = lines_by_account
            .get(&account.id)
            .map_or_default(Vec::as_slice);
        let quotes = if providers::is_never_market_priced(account) {
            &empty_quotes
        } else if account.account_type == AccountType::Crypto {
            &crypto_quotes
        } else {
            &non_crypto_quotes
        };
        let logos = if account.account_type == AccountType::Crypto {
            &crypto_logos_map
        } else {
            &non_crypto_logos
        };
        let history = moves_by_account
            .get(&account.id)
            .map_or_default(|moves| LineHistory::of(moves, lines));
        result.insert(
            account.id,
            lines
                .iter()
                .map(|h| to_response(account, h, quotes, logos, &coins, &history))
                .collect(),
        );
    }
    Ok(result)
}

/// By price, highest first, unpriced lines before them, then by ticker. Sorted in Rust: SQLite
/// stores amounts as text and would order them as such.
async fn by_price_desc(db: impl DbExec<'_>, account_id: i64) -> db::Result<Vec<AccountHolding>> {
    // allowed(any-member): the callers check the account first
    let mut rows: Vec<AccountHolding> = db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE h.account_id = ?1 \
         ORDER BY h.ticker"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await?;
    rows.iter_mut().for_each(fix_holding);
    sort_by_price_desc(&mut rows);
    Ok(rows)
}

async fn by_price_desc_for_accounts(
    db: impl DbExec<'_>,
    account_ids: &[i64],
) -> db::Result<HashMap<i64, Vec<AccountHolding>>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    // allowed(any-member): the callers check the account first
    let mut rows: Vec<AccountHolding> = db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE h.account_id IN (SELECT value FROM json_each(?1)) \
         ORDER BY h.account_id, h.ticker"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    rows.iter_mut().for_each(fix_holding);
    let mut grouped: HashMap<i64, Vec<AccountHolding>> = HashMap::new();
    for row in rows {
        grouped.entry(row.account_id).or_default().push(row);
    }
    for lines in grouped.values_mut() {
        sort_by_price_desc(lines);
    }
    Ok(grouped)
}

fn sort_by_price_desc(rows: &mut [AccountHolding]) {
    rows.sort_by(|a, b| match (a.current_price, b.current_price) {
        (None, None) => a.ticker.cmp(&b.ticker),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(pa), Some(pb)) => pb.cmp(&pa).then_with(|| a.ticker.cmp(&b.ticker)),
    });
}

fn fix_holding(h: &mut AccountHolding) {
    h.quantity = column(h.quantity, 8);
    for field in [
        &mut h.average_buy_in,
        &mut h.current_price,
        &mut h.provider_value_eur,
        &mut h.provider_pnl_eur,
    ] {
        *field = field.map(|v| column(v, 8));
    }
}

/// logosFor: a crypto account asks the crypto logo source, any other one reads the stored marks.
async fn logos_for(
    conn: &mut DbHandle<'_>,
    crypto_logos: &CoinGecko,
    account: &Account,
    lines: &[AccountHolding],
) -> db::Result<HashMap<String, LogoUrls>> {
    let tickers: BTreeSet<String> = valuation::tickers_of(lines);
    if tickers.is_empty() {
        return Ok(HashMap::new());
    }
    if account.account_type != AccountType::Crypto {
        let followed = price_alias::aliases_of(&mut *conn, account.member_id).await?;
        return instrument_logo::stored_urls_following(conn, &tickers, &followed).await;
    }
    Ok(crypto_logos
        .logo_urls(&tickers)
        .await
        .into_iter()
        .map(|(ticker, url)| {
            (
                ticker,
                LogoUrls {
                    light: Some(url),
                    dark: None,
                },
            )
        })
        .collect())
}

/// The coins' names in the crypto registry, by upper-cased ticker.
async fn coin_names(
    db: impl DbExec<'_>,
    tickers: &BTreeSet<String>,
) -> db::Result<HashMap<String, String>> {
    if tickers.is_empty() {
        return Ok(HashMap::new());
    }
    let keys: Vec<&str> = tickers.iter().map(String::as_str).collect();
    let rows: Vec<(String, String)> = db::query_as(db::sql!(
        "SELECT ticker, name FROM crypto_asset WHERE ticker IN (SELECT value FROM json_each(?1))"
    ))
    .bind(keys.as_slice())
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn coin_names_for(
    conn: &mut DbHandle<'_>,
    account: &Account,
    lines: &[AccountHolding],
) -> db::Result<HashMap<String, String>> {
    if account.account_type != AccountType::Crypto {
        return Ok(HashMap::new());
    }
    coin_names(conn, &valuation::tickers_of(lines)).await
}

/// What the line is called on screen: a coin known only by its symbol takes its registry name, a
/// share or a fund the everyday form of its registered one. A line only its provider values (a
/// loan, a savings-plan fund) has a name written for the member already.
fn shown_name(
    account: &Account,
    holding: &AccountHolding,
    coins: &HashMap<String, String>,
) -> Option<String> {
    let name = holding.name.as_deref().filter(|n| !java_is_blank(n));
    if account.account_type == AccountType::Crypto {
        return name
            .filter(|n| !n.eq_ignore_ascii_case(&holding.ticker))
            .map(str::to_owned)
            .or_else(|| coins.get(&holding.ticker.to_uppercase()).cloned())
            .or_else(|| holding.name.clone());
    }
    if providers::is_never_market_priced(account) {
        return holding.name.clone();
    }
    display_name_of(holding.name.as_deref(), &holding.ticker)
}

/// toHoldingResponse.
fn to_response(
    account: &Account,
    holding: &AccountHolding,
    quotes: &HashMap<String, Quote>,
    logos: &HashMap<String, LogoUrls>,
    coins: &HashMap<String, String>,
    history: &LineHistory,
) -> HoldingResponse {
    let valued = valuation::value_holding(account, holding, quotes);
    let logo = (!java_is_blank(&holding.ticker))
        .then(|| holding.ticker.to_uppercase())
        .and_then(|k| logos.get(&k));
    let name = shown_name(account, holding, coins);
    HoldingResponse {
        registered_name: holding.name.clone().filter(|n| name.as_ref() != Some(n)),
        ticker: holding.ticker.clone(),
        isin: (account.account_type != AccountType::Crypto)
            .then(|| holding.isin.clone())
            .flatten(),
        name,
        logo_url: logo.and_then(|l| l.light.clone()),
        logo_url_dark: logo.and_then(|l| l.dark.clone()),
        quantity: holding.quantity,
        average_buy_in: holding.average_buy_in,
        current_price: valued.current_price,
        quote_currency: valued.quote_currency,
        current_value_eur: valued.current_value_eur,
        cost_basis_eur: valued.cost_basis_eur,
        pnl_eur: valued.pnl_eur,
        pnl_percent: valued.pnl_percent,
        held_since: history.since.get(&holding.ticker).copied(),
        cost_from_receipts: history.received.contains_key(&holding.ticker),
        price_updated_at: valued.price_updated_at,
        price_as_of: valued.price_as_of,
        price_stale: valued.price_stale,
        provider_wealth_tier: holding.provider_wealth_tier,
    }
}

async fn list_batch(
    State(state): State<AppState>,
    auth: Auth,
    RawQuery(query): RawQuery,
) -> AppResult<axum::Json<HashMap<i64, Vec<HoldingResponse>>>> {
    let ids = Params::parse(query.as_deref()).required_longs("accountIds")?;
    let mut conn = state.db.pool_handle();
    let lines = owned_holdings_batch(
        &mut conn,
        &*state.ledger.screen_prices,
        state.market.coingecko(),
        &ids,
        auth.member_id,
        state.clock.today(),
    )
    .await?;
    Ok(axum::Json(lines))
}

async fn list(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<HoldingResponse>>> {
    let mut conn = state.db.pool_handle();
    let lines = owned_holdings(
        &mut conn,
        &*state.ledger.screen_prices,
        state.market.coingecko(),
        id,
        auth.member_id,
        state.clock.today(),
    )
    .await?;
    Ok(axum::Json(lines))
}

/// A member's edit of a line invalidates the broker's value and P&L as a pair, except where the
/// provider's value is the line's only valuation (CORUM Life, an insurer contract, or a
/// never-market-priced account): the P&L is then recomputed from the edited cost basis.
pub(crate) fn invalidate_provider_valuation(account: &Account, draft: &mut HoldingDraft) {
    if !account.is_synced_corum_life()
        && !account.is_synced_yomoni_life()
        && !providers::is_insurer_contract(account)
        && !providers::is_never_market_priced(account)
    {
        draft.provider_value_eur = None;
    }
    draft.provider_pnl_eur = None;
}

fn holding_not_found() -> AppError {
    AppError::NotFound("Holding not found".to_owned())
}

async fn update(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
    Json(request): Json<HoldingRequest>,
) -> AppResult<axum::Json<HoldingResponse>> {
    let mut tx = state.db.begin().await?;
    let account = accounts::get_or_throw(&mut tx, id, auth.member_id).await?;
    let holding = holdings::find_by_account_and_ticker(&mut tx, id, &ticker)
        .await?
        .ok_or_else(holding_not_found)?;
    let mut draft = HoldingDraft::from(&holding);
    // A synced account owns its quantity: the chain or the exchange reports it.
    let quantity = request.quantity.filter(|_| account.is_manual);
    if let Some(q) = quantity {
        draft.quantity = q;
    }
    if let Some(buy_in) = request.average_buy_in {
        draft.average_buy_in = Some(buy_in);
    }
    invalidate_provider_valuation(&account, &mut draft);
    let mut saved = holdings::update(&mut tx, holding.id, &draft, state.clock.now()).await?;
    tx.commit().await?;
    fix_holding(&mut saved);
    // Java answers with the entity it set, so the request's scale, not the column's.
    if let Some(q) = quantity {
        saved.quantity = q;
    }
    if let Some(buy_in) = request.average_buy_in {
        saved.average_buy_in = Some(buy_in);
    }
    let lines = std::slice::from_ref(&saved);
    let today = state.clock.today();
    let quotes = valuation::quotes_for(&*state.ledger.prices, &account, lines, today).await;
    let mut conn = state.db.pool_handle();
    let logos = logos_for(&mut conn, state.market.coingecko(), &account, lines).await?;
    let coins = coin_names_for(&mut conn, &account, lines).await?;
    let moves = transactions::find_security_moves(&mut conn, &[id]).await?;
    let history = LineHistory::of(&moves, lines);
    Ok(axum::Json(to_response(
        &account, &saved, &quotes, &logos, &coins, &history,
    )))
}

async fn remove(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, ticker)): Path<(i64, String)>,
) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    accounts::get_or_throw(&mut tx, id, auth.member_id).await?;
    let holding = holdings::find_by_account_and_ticker(&mut tx, id, &ticker)
        .await?
        .ok_or_else(holding_not_found)?;
    // The callers check the account first.
    db::query(db::sql_any_member!(
        "DELETE FROM account_holding WHERE id = ?1"
    ))
    .bind(holding.id)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
