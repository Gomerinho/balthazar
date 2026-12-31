//! IbkrFlexClient: the two-step Flex Web Service flow (SendRequest, then GetStatement polled
//! until the statement is generated) and the Open Positions parser.

use std::str::FromStr;
use std::time::Duration;

use axum::http::header::USER_AGENT;
use chrono::{Datelike, Days, NaiveDate, Weekday};
use rust_decimal::Decimal;

use super::xml::{self, Element};
use crate::AppState;
use crate::http::body::{ReadBodyError, read_capped_text};
use crate::ledger::sidecar::SidecarErrorCode;
use crate::ledger::sync_error::{SyncError, SyncErrorKind};
use crate::ledger::sync_values::{java_is_blank, java_trim};

const VERSION: &str = "3";
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// How many times GetStatement is polled while IBKR is still generating the report.
const MAX_POLLS: u32 = 8;
/// Base wait between polls; IBKR needs a few seconds and rate-limits to about one request a second.
const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// The longest fd/td range IBKR accepts in one request is 366 days; a year is asked at a time.
/// Observed on 2026-12-03: an 18-month range answers 1023, and a range before the account opened 1003.
const WINDOW_DAYS: u64 = 365;
/// Too many requests from this token (about ten a minute); the trade history takes several.
const RATE_LIMITED: &str = "1018";
const MAX_RATE_LIMIT_RETRIES: u32 = 3;
/// Pause between two dated requests, to stay under the rate limit.
pub const WINDOW_PAUSE: Duration = Duration::from_secs(3);
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(10);

/// "Token has expired." (1012) and "Token is invalid." (1015): only a new token helps.
const TOKEN_REFUSED: [&str; 2] = ["1012", "1015"];

/// One open position as IBKR reports it; amounts in the security's native currency, which
/// fx_rate_to_base converts to the account's IBKR base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrPosition {
    pub account_id: Option<String>,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub description: Option<String>,
    pub currency: Option<String>,
    pub asset_category: Option<String>,
    /// "SUMMARY" or "LOT".
    pub level_of_detail: Option<String>,
    pub position: Option<Decimal>,
    pub mark_price: Option<Decimal>,
    pub cost_basis_price: Option<Decimal>,
    pub fx_rate_to_base: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrAccountData {
    pub account_id: String,
    pub positions: Vec<IbkrPosition>,
    /// From the optional AccountInformation section; None when the query does not enable it.
    pub base_currency: Option<String>,
    /// AccountInformation's dateOpened: where the trade history starts.
    pub date_opened: Option<NaiveDate>,
    /// Whether the query carries the Trades section, so the trade history can be fetched.
    pub reports_trades: bool,
    /// The FlexStatement's toDate: the day the positions describe, so the day the trade history
    /// must be fetched through for the two to match.
    pub statement_date: Option<NaiveDate>,
    /// The Cash Report's base-currency summary (`endingCash` of the `BASE_SUMMARY` row): the
    /// account's cash in every currency, in the base currency. None when the query does not
    /// carry the section.
    pub cash: Option<Decimal>,
}

/// One executed purchase or sale. Amounts are in the trade currency, which fx_rate_to_base
/// converts to the account's IBKR base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrTrade {
    pub trade_id: String,
    pub account_id: String,
    pub trade_date: NaiveDate,
    pub is_buy: bool,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub description: Option<String>,
    pub currency: Option<String>,
    pub asset_category: Option<String>,
    /// Always positive; the side says which way the shares moved.
    pub quantity: Decimal,
    pub trade_price: Option<Decimal>,
    /// IBKR's commission, as the positive amount paid, in commission_currency.
    pub commission: Option<Decimal>,
    pub commission_currency: Option<String>,
    /// What the trade moved in cash, commission included: negative for a purchase.
    pub net_cash: Option<Decimal>,
    pub fx_rate_to_base: Option<Decimal>,
}

/// Runs the Open Positions Flex Query and returns the positions grouped by IBKR account.
pub async fn fetch_open_positions(
    state: &AppState,
    token: &str,
    query_id: &str,
) -> Result<Vec<IbkrAccountData>, SyncError> {
    let base = state.config.sync_url("ibkr-flex");
    let reference_code = send_request(state, base, token, query_id, None).await?;
    let statement = poll_statement(state, base, token, &reference_code).await?;
    parse_open_positions(&statement)
}

/// Runs the same query over `from..=to` with the fd/td override, one request per window of at
/// most a year (IBKR refuses longer ranges), and returns every reported trade.
pub async fn fetch_trades(
    state: &AppState,
    token: &str,
    query_id: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<IbkrTrades, SyncError> {
    let base = state.config.sync_url("ibkr-flex");
    let mut trades = IbkrTrades::default();
    for (index, (start, end)) in windows(from, to).into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(WINDOW_PAUSE).await;
        }
        // Any error fails the whole history, 1003 ("Statement is not available") included: a
        // window is never taken as empty, which would lose its trades for good.
        let reference_code = send_request(state, base, token, query_id, Some((start, end))).await?;
        let statement = poll_statement(state, base, token, &reference_code).await?;
        let parsed = parse_trades(&statement)?;
        trades.executions.extend(parsed.executions);
        trades.cancelled.extend(parsed.cancelled);
        trades.cash_days.extend(parsed.cash_days);
    }
    Ok(trades)
}

/// `from..=to` cut into consecutive windows of at most WINDOW_DAYS days, oldest first. No window
/// ends on a Saturday: IBKR answers 1003 ("Statement is not available") to any range whose `td`
/// is a Saturday, whatever the query (checked live on 2026-12-03; a Sunday, a holiday or a
/// Saturday `fd` answer). The window ends the Friday before; a lone Saturday, which has no
/// trade, is not asked.
fn windows(from: NaiveDate, to: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut windows = Vec::new();
    let mut start = from;
    while start <= to {
        let mut end = (start + Days::new(WINDOW_DAYS - 1)).min(to);
        if end.weekday() == Weekday::Sat {
            if end == start {
                start = end + Days::new(1);
                continue;
            }
            end = end - Days::new(1);
        }
        windows.push((start, end));
        start = end + Days::new(1);
    }
    windows
}

async fn send_request(
    state: &AppState,
    base: &str,
    token: &str,
    query_id: &str,
    range: Option<(NaiveDate, NaiveDate)>,
) -> Result<String, SyncError> {
    let mut url = format!(
        "{base}/SendRequest?t={}&q={}&v={VERSION}",
        url_encode(token),
        url_encode(query_id)
    );
    if let Some((from, to)) = range {
        url.push_str(&format!(
            "&fd={}&td={}",
            from.format("%Y%m%d"),
            to.format("%Y%m%d")
        ));
    }
    let mut attempt = 0;
    let root = loop {
        let root = parse(&get(state, &url).await?)?;
        let code = child_text(&root, "ErrorCode");
        // Only the background history waits: the positions answer a page that is waiting.
        if range.is_some()
            && code.as_deref() == Some(RATE_LIMITED)
            && attempt < MAX_RATE_LIMIT_RETRIES
        {
            attempt += 1;
            tracing::info!(
                "IBKR Flex answered {}, waiting {}s",
                code.as_deref().unwrap_or_default(),
                (RATE_LIMIT_WAIT * attempt).as_secs()
            );
            tokio::time::sleep(RATE_LIMIT_WAIT * attempt).await;
            continue;
        }
        break root;
    };
    let status = child_text(&root, "Status");
    if status
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("Success"))
    {
        let reference_code = child_text(&root, "ReferenceCode")
            .filter(|code| !java_is_blank(code))
            .ok_or_else(|| {
                SyncError::uncoded(
                    "IBKR did not return a reference code. Check your token and query id.",
                )
                .kind(SyncErrorKind::FormatChanged)
            })?;
        tracing::info!("IBKR Flex SendRequest OK");
        return Ok(reference_code);
    }
    Err(fail_from_error(
        &root,
        &format!(
            "IBKR rejected the Flex request (root={}, status={})",
            root.name,
            status.as_deref().unwrap_or("null")
        ),
    ))
}

async fn poll_statement(
    state: &AppState,
    base: &str,
    token: &str,
    reference_code: &str,
) -> Result<String, SyncError> {
    let url = format!(
        "{base}/GetStatement?t={}&q={}&v={VERSION}",
        url_encode(token),
        url_encode(reference_code)
    );
    for attempt in 0..MAX_POLLS {
        let body = get(state, &url).await?;
        let root = parse(&body)?;
        if root.name == "FlexQueryResponse" {
            return Ok(body);
        }
        if is_generation_in_progress(&root) {
            tracing::info!(
                "IBKR statement not ready yet (attempt {}/{MAX_POLLS}), waiting {}s",
                attempt + 1,
                POLL_INTERVAL.as_secs()
            );
            tokio::time::sleep(POLL_INTERVAL * (1 + attempt / 2)).await;
            continue;
        }
        let status = child_text(&root, "Status");
        return Err(fail_from_error(
            &root,
            &format!(
                "IBKR could not deliver the statement (root={}, status={})",
                root.name,
                status.as_deref().unwrap_or("null")
            ),
        ));
    }
    Err(SyncError::uncoded(format!(
        "IBKR statement was still generating after {MAX_POLLS} attempts. Please try again in a minute."
    ))
    .kind(SyncErrorKind::NETWORK))
}

/// IBKR signals a statement still being generated with error code 1019; the message is matched
/// too so a renumbered code does not turn a transient wait into a hard failure.
fn is_generation_in_progress(root: &Element) -> bool {
    if child_text(root, "ErrorCode").as_deref() == Some("1019") {
        return true;
    }
    child_text(root, "ErrorMessage").is_some_and(|message| {
        let lower = message.to_lowercase();
        lower.contains("in progress") || lower.contains("try again") || lower.contains("generat")
    })
}

fn fail_from_error(root: &Element, context: &str) -> SyncError {
    let code = child_text(root, "ErrorCode");
    let message = child_text(root, "ErrorMessage");
    tracing::error!(
        "IBKR Flex error (code={}, message={})",
        code.as_deref().unwrap_or("null"),
        message.as_deref().unwrap_or("null")
    );
    let token_refused = code.as_deref().is_some_and(|c| TOKEN_REFUSED.contains(&c));
    let kind = match code.as_deref() {
        Some(RATE_LIMITED) => SyncErrorKind::RateLimited,
        _ => SyncErrorKind::Refused,
    };
    let detail = message.as_deref().unwrap_or(context);
    let suffix = code.map_or_default(|c| format!(" (code {c})"));
    let detail = format!("Interactive Brokers: {detail}{suffix}");
    if token_refused {
        return SyncError::new(SidecarErrorCode::SessionExpired, detail);
    }
    SyncError::uncoded(detail).kind(kind)
}

async fn get(state: &AppState, url: &str) -> Result<String, SyncError> {
    let unreachable = |error: reqwest::Error| {
        let reason = if error.is_timeout() {
            "request timed out".to_owned()
        } else {
            // without_url: the URL carries the Flex token.
            error.without_url().to_string()
        };
        SyncError::uncoded(format!("Unable to reach Interactive Brokers: {reason}"))
            .kind(SyncErrorKind::NETWORK)
    };
    let response = state
        .http
        .get(url)
        .timeout(TIMEOUT)
        .header(USER_AGENT, "picsou-finance")
        .send()
        .await
        .map_err(unreachable)?;
    let status = response.status();
    if status.as_u16() >= 400 {
        return Err(SyncError::uncoded(format!(
            "Interactive Brokers returned HTTP {}. Please check your token and try again.",
            status.as_u16()
        ))
        .kind(SyncErrorKind::of_status(status.as_u16())));
    }
    let body = read_capped_text(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(|e| match e {
            ReadBodyError::Transport(err) => unreachable(err),
            ReadBodyError::TooLarge { limit } => {
                tracing::error!("IBKR Flex response exceeded {limit} bytes");
                SyncError::uncoded("Interactive Brokers returned an unexpected (non-XML) response.")
                    .kind(SyncErrorKind::FormatChanged)
            }
        })?;
    if java_is_blank(&body) {
        return Err(SyncError::uncoded(
            "Interactive Brokers returned an empty response. Please try again.",
        )
        .kind(SyncErrorKind::FormatChanged));
    }
    Ok(body)
}

fn parse(body: &str) -> Result<Element, SyncError> {
    xml::parse(body).map_err(|_| {
        // The length only: a statement carries the member's positions and account ids.
        tracing::error!(
            "Failed to parse IBKR Flex response as XML ({} chars)",
            body.encode_utf16().count()
        );
        SyncError::uncoded("Interactive Brokers returned an unexpected (non-XML) response.")
            .kind(SyncErrorKind::FormatChanged)
    })
}

/// The trimmed text of the first descendant with that tag.
fn child_text(parent: &Element, tag: &str) -> Option<String> {
    parent
        .descendants(tag)
        .first()
        .map(|element| java_trim(&element.text_content()).to_owned())
}

fn attr(element: &Element, name: &str) -> Option<String> {
    element.attribute(name).map(|v| java_trim(v).to_owned())
}

fn non_blank(element: &Element, name: &str) -> Option<String> {
    attr(element, name).filter(|v| !java_is_blank(v))
}

/// A numeric attribute; absent, blank or unparseable is None.
fn decimal(element: &Element, name: &str) -> Option<Decimal> {
    let raw = attr(element, name).filter(|v| !java_is_blank(v))?;
    let parsed = parse_big_decimal(&raw);
    if parsed.is_none() {
        tracing::warn!("IBKR position: non-numeric {name}, treating as null");
    }
    parsed
}

/// new BigDecimal(String): an optional sign, digits with an optional point, an optional exponent.
fn parse_big_decimal(raw: &str) -> Option<Decimal> {
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (raw, None),
    };
    let unsigned = mantissa.strip_prefix(['+', '-']).unwrap_or(mantissa);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits_only = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits_only(whole) || !digits_only(fraction) {
        return None;
    }
    let mut normalized = String::with_capacity(mantissa.len() + 1);
    if mantissa.starts_with('-') {
        normalized.push('-');
    }
    normalized.push_str(if whole.is_empty() { "0" } else { whole });
    if !fraction.is_empty() {
        normalized.push('.');
        normalized.push_str(fraction);
    }
    let value = Decimal::from_str_exact(&normalized).ok()?;
    match exponent {
        None => Some(value),
        Some(exponent) => {
            let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            if unsigned.is_empty() || !digits_only(unsigned) {
                return None;
            }
            let shift = i64::from_str(exponent.strip_prefix('+').unwrap_or(exponent)).ok()?;
            let scale = i64::from(value.scale()).checked_sub(shift)?;
            if scale >= 0 {
                let mut shifted = value;
                shifted.set_scale(u32::try_from(scale).ok()?).ok()?;
                Some(shifted)
            } else {
                let factor = Decimal::try_from_i128_with_scale(
                    10_i128.checked_pow(u32::try_from(scale.checked_neg()?).ok()?)?,
                    0,
                )
                .ok()?;
                let mut unscaled = value;
                unscaled.set_scale(0).ok()?;
                unscaled.checked_mul(factor)
            }
        }
    }
}

/// URLEncoder.encode(s, UTF_8): form encoding, space as +.
fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The OpenPosition rows of a FlexQueryResponse grouped by account, in document order. Accounts
/// come from the FlexStatement elements too, so a fully liquidated account is still returned
/// (with no position) and its stale holdings get purged.
pub fn parse_open_positions(statement: &str) -> Result<Vec<IbkrAccountData>, SyncError> {
    let root = parse(statement)?;
    let base_currencies: Vec<(String, String)> = root
        .self_and_descendants("AccountInformation")
        .into_iter()
        .filter_map(|info| Some((non_blank(info, "accountId")?, non_blank(info, "currency")?)))
        .collect();
    let opened_dates: Vec<(String, NaiveDate)> = root
        .self_and_descendants("AccountInformation")
        .into_iter()
        .filter_map(|info| Some((non_blank(info, "accountId")?, date(info, "dateOpened")?)))
        .collect();
    let statement_dates: Vec<(String, NaiveDate)> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter_map(|statement| {
            Some((
                non_blank(statement, "accountId")?,
                date(statement, "toDate")?,
            ))
        })
        .collect();
    let cash: Vec<(String, Decimal)> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter_map(|statement| {
            // With "Breakout by Day" the section has one summary per day: the latest is today's.
            let summary = statement
                .descendants("CashReportCurrency")
                .into_iter()
                .filter(|row| {
                    attr(row, "currency").is_some_and(|c| c.eq_ignore_ascii_case("BASE_SUMMARY"))
                })
                .max_by_key(|row| date(row, "toDate"))?;
            Some((
                non_blank(statement, "accountId")?,
                decimal(summary, "endingCash")?,
            ))
        })
        .collect();
    // A query with the Trades section reports <Trades/> even on a day without any.
    let with_trades: Vec<String> = root
        .self_and_descendants("FlexStatement")
        .into_iter()
        .filter(|statement| !statement.descendants("Trades").is_empty())
        .filter_map(|statement| non_blank(statement, "accountId"))
        .collect();

    let mut accounts: Vec<(String, Vec<IbkrPosition>)> = Vec::new();
    // A row without its own accountId (the column is optional on the query) belongs to the
    // statement it sits in, which always names its account. Each row is paired with that account
    // once, statement by statement; rows outside any named statement keep no owner.
    let mut rows: Vec<(&Element, Option<String>)> = Vec::new();
    for statement in root.self_and_descendants("FlexStatement") {
        let owner = non_blank(statement, "accountId");
        for row in statement.descendants("OpenPosition") {
            rows.push((row, owner.clone()));
        }
        let Some(account_id) = owner else {
            continue;
        };
        if accounts.iter().any(|(id, _)| *id == account_id) {
            // One section per day of a multi-day query: merging them would multiply every
            // quantity by the number of days.
            return Err(SyncError::uncoded(format!(
                "The Flex statement contains several sections for account {account_id} — set the \
                 Flex Query period to 'Last Business Day' (and disable any day-by-day breakout) so \
                 positions are a single snapshot."
            )));
        }
        accounts.push((account_id, Vec::new()));
    }

    if rows.is_empty() {
        // A bare OpenPositions document, without FlexStatement around its rows.
        rows = root
            .self_and_descendants("OpenPosition")
            .into_iter()
            .map(|row| (row, None))
            .collect();
    }
    for (row, owner) in &rows {
        let position = IbkrPosition {
            account_id: non_blank(row, "accountId").or_else(|| owner.clone()),
            isin: non_blank(row, "isin"),
            symbol: non_blank(row, "symbol"),
            description: non_blank(row, "description"),
            currency: non_blank(row, "currency"),
            asset_category: non_blank(row, "assetCategory"),
            level_of_detail: non_blank(row, "levelOfDetail"),
            position: decimal(row, "position"),
            mark_price: decimal(row, "markPrice"),
            cost_basis_price: decimal(row, "costBasisPrice"),
            fx_rate_to_base: decimal(row, "fxRateToBase"),
        };
        let key = position.account_id.clone().unwrap_or_default();
        match accounts.iter_mut().find(|(id, _)| *id == key) {
            Some((_, positions)) => positions.push(position),
            None => accounts.push((key, vec![position])),
        }
    }

    let result: Vec<IbkrAccountData> = accounts
        .into_iter()
        .map(|(account_id, positions)| {
            let base_currency = base_currencies
                .iter()
                .rev()
                .find(|(id, _)| *id == account_id)
                .map(|(_, currency)| currency.clone());
            let date_opened = opened_dates
                .iter()
                .rev()
                .find(|(id, _)| *id == account_id)
                .map(|(_, date)| *date);
            let reports_trades = with_trades.contains(&account_id);
            let statement_date = statement_dates
                .iter()
                .find(|(id, _)| *id == account_id)
                .map(|(_, date)| *date);
            let cash = cash
                .iter()
                .find(|(id, _)| *id == account_id)
                .map(|(_, amount)| *amount);
            IbkrAccountData {
                account_id,
                positions,
                base_currency,
                date_opened,
                reports_trades,
                statement_date,
                cash,
            }
        })
        .collect();
    tracing::info!(
        "IBKR Flex parsed {} open positions across {} account(s)",
        rows.len(),
        result.len()
    );
    Ok(result)
}

/// The trades of a statement: the executions, the ids of the executions IBKR cancelled, and the
/// cash of each day when the Cash Report is broken out by day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IbkrTrades {
    pub executions: Vec<IbkrTrade>,
    /// origTradeID of every cancellation row ("BUY (Ca.)"): the execution it reverses.
    pub cancelled: Vec<String>,
    /// The Cash Report's base-currency summary of each day, when the section is broken out by day.
    pub cash_days: Vec<IbkrCashDay>,
}

/// An account's cash at the end of one day, every currency in the base currency: the
/// `endingCash` of a Cash Report `BASE_SUMMARY` row covering that day alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IbkrCashDay {
    pub account_id: String,
    pub date: NaiveDate,
    pub cash: Decimal,
}

/// The executed purchases and sales of a statement, in document order. Order and summary rows
/// (another levelOfDetail than EXECUTION) and rows missing an id, a date or a quantity are left
/// out; a cancellation ("BUY (Ca.)", "SELL (Ca.)") names the execution it reverses, which the
/// caller drops. A correction is a cancellation followed by a new execution.
pub fn parse_trades(statement: &str) -> Result<IbkrTrades, SyncError> {
    let root = parse(statement)?;
    let mut trades = Vec::new();
    let mut cancelled = Vec::new();
    for row in root.self_and_descendants("Trade") {
        if non_blank(row, "levelOfDetail")
            .is_some_and(|level| !level.eq_ignore_ascii_case("EXECUTION"))
        {
            continue;
        }
        let side = non_blank(row, "buySell").unwrap_or_default();
        if side.to_uppercase().contains("(CA.)") {
            if let Some(original) = non_blank(row, "origTradeID") {
                cancelled.push(original);
            } else {
                tracing::warn!(
                    "IBKR: a cancelled trade has no origTradeID; enable the 'Orig Trade ID' \
                 column on the Flex Query so the cancelled execution is not imported"
                );
            }
            continue;
        }
        let is_buy = match Some(side.as_str()).filter(|s| !s.is_empty()) {
            Some(side) if side.eq_ignore_ascii_case("BUY") => true,
            Some(side) if side.eq_ignore_ascii_case("SELL") => false,
            other => {
                tracing::warn!(
                    "IBKR: skipping trade with buySell '{}'",
                    other.unwrap_or("null")
                );
                continue;
            }
        };
        let (Some(trade_id), Some(account_id), Some(trade_date), Some(quantity)) = (
            non_blank(row, "tradeID"),
            non_blank(row, "accountId"),
            date(row, "tradeDate"),
            decimal(row, "quantity").filter(|q| !q.is_zero()),
        ) else {
            tracing::warn!("IBKR: skipping trade without id, account, date or quantity");
            continue;
        };
        trades.push(IbkrTrade {
            trade_id,
            account_id,
            trade_date,
            is_buy,
            isin: non_blank(row, "isin"),
            symbol: non_blank(row, "symbol"),
            description: non_blank(row, "description"),
            currency: non_blank(row, "currency"),
            asset_category: non_blank(row, "assetCategory"),
            quantity: quantity.abs(),
            trade_price: decimal(row, "tradePrice"),
            commission: decimal(row, "ibCommission").map(|c| c.abs()),
            commission_currency: non_blank(row, "ibCommissionCurrency"),
            net_cash: decimal(row, "netCash"),
            fx_rate_to_base: decimal(row, "fxRateToBase"),
        });
    }
    Ok(IbkrTrades {
        executions: trades,
        cancelled,
        cash_days: cash_days(&root),
    })
}

/// The day-by-day base-currency cash of a dated statement. A summary covering several days (the
/// Cash Report without "Breakout by Day") gives one figure for the whole range, which cannot be
/// spread over its days: it is left out, with a warning.
fn cash_days(root: &Element) -> Vec<IbkrCashDay> {
    let mut days = Vec::new();
    let mut ranges = 0usize;
    for statement in root.self_and_descendants("FlexStatement") {
        let owner = non_blank(statement, "accountId");
        for row in statement.descendants("CashReportCurrency") {
            if !attr(row, "currency").is_some_and(|c| c.eq_ignore_ascii_case("BASE_SUMMARY")) {
                continue;
            }
            let (Some(from), Some(to), Some(cash)) = (
                date(row, "fromDate"),
                date(row, "toDate"),
                decimal(row, "endingCash"),
            ) else {
                continue;
            };
            if from != to {
                ranges += 1;
                continue;
            }
            let Some(account_id) = non_blank(row, "accountId").or_else(|| owner.clone()) else {
                continue;
            };
            days.push(IbkrCashDay {
                account_id,
                date: to,
                cash,
            });
        }
    }
    if ranges > 0 {
        tracing::warn!(
            "IBKR: the Cash Report covers {ranges} range(s) in one figure; enable its 'Breakout \
             by Day' option to draw the cash in the history"
        );
    }
    days
}

/// A Flex date: yyyyMMdd (IBKR's default) or yyyy-MM-dd; a time after ';' is ignored. The
/// day-first and month-first formats are ambiguous and read as absent.
fn date(element: &Element, name: &str) -> Option<NaiveDate> {
    let raw = attr(element, name).filter(|v| !java_is_blank(v))?;
    let day = raw.split([';', ' ', ',']).next().unwrap_or_default();
    let parsed = NaiveDate::parse_from_str(day, "%Y%m%d")
        .or_else(|_| NaiveDate::parse_from_str(day, "%Y-%m-%d"))
        .ok();
    if parsed.is_none() {
        tracing::warn!(
            "IBKR: unreadable {name}='{raw}', set the Flex Query date format to yyyyMMdd"
        );
    }
    parsed
}
