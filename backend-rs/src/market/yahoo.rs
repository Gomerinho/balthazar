//! YahooFinancePriceProvider: stock and ETF quotes, FX pairs, daily and hourly series, dividend
//! history and the symbol catalog (SymbolCatalogPort), all from the unauthenticated chart and
//! search endpoints.
//!
//! Prices are converted to EUR with Yahoo's own {CURRENCY}EUR=X pair, cached 15 minutes (a miss
//! 60 seconds). London pence (GBp, GBX) is GBP/100.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use futures::stream::{self, StreamExt};
use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::sync::watch;

use crate::clock::AppClock;
use crate::http::body::MAX_RESPONSE_BYTES;
use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::instrument::normalize_isin;
use crate::ledger::providers;

use super::answer::{self, AnswerError, Double, Field, Row, nullable};
use super::cooldown::YahooCooldown;
use super::num;

const PROVIDER: &str = "Yahoo";
const TIMEOUT: Duration = Duration::from_secs(10);
/// The symbol-catalog calls run on write paths, where a verification is worth less than a price.
const VERIFY_TIMEOUT: Duration = Duration::from_secs(3);
const SERIES_TIMEOUT: Duration = Duration::from_secs(15);
/// Dividend events kept per ticker, newest ex-dates.
pub const MAX_DIVIDEND_EVENTS: usize = 200;
const FX_CACHE_TTL: chrono::Duration = chrono::Duration::minutes(15);
const FX_MISS_CACHE_TTL: chrono::Duration = chrono::Duration::seconds(60);
/// Maximum concurrent Yahoo chart fetches inside one `prices_eur` batch.
/// Keeps latency low on multi-ticker portfolios without triggering Yahoo burst rate limits.
const PRICE_LOOKUPS_IN_FLIGHT: usize = 4;

/// The tickers Yahoo defers to CoinGecko.
const CRYPTO_TICKERS: [&str; 10] = [
    "BTC", "ETH", "SOL", "BNB", "ADA", "XRP", "DOGE", "DOT", "MATIC", "AVAX",
];

static SYMBOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\^[A-Z0-9][A-Z0-9.=-]{0,18}|[A-Z0-9][A-Z0-9.=-]{0,19})$").expect("regex")
});
static ISIN_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z]{2}[A-Z0-9]{9}[A-Z0-9]$").expect("regex"));

/// Yahoo's sector as the key the breakdowns use: lower-cased and underscored.
fn sector_key(sector: &str) -> String {
    sector.to_lowercase().replace(' ', "_")
}

/// The first sector the search quotes carry, as Yahoo spells it.
fn listing_sector(quotes: &[SearchQuote]) -> Option<&str> {
    quotes
        .iter()
        .filter_map(|q| q.sector.as_deref())
        .map(str::trim)
        .find(|sector| !sector.is_empty())
}

#[derive(Deserialize)]
struct ChartAnswer {
    chart: Chart,
}

#[derive(Deserialize)]
struct Chart {
    #[serde(deserialize_with = "nullable")]
    result: Option<Vec<Option<ChartResult>>>,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct ChartResult {
    meta: ChartMeta,
    /// Left out, with the closes, when nothing was traded in the range. Read with `series`.
    timestamp: Option<Vec<Row<Option<i64>>>>,
    indicators: Option<Indicators>,
    /// Left out when the range has no dividend.
    events: Option<Events>,
}

#[derive(Deserialize)]
struct ChartMeta {
    /// Without it a price in dollars would pass for euros.
    #[serde(default)]
    currency: Field<String>,
    #[serde(rename = "regularMarketPrice", default)]
    price: Field<Double>,
    #[serde(rename = "instrumentType", default)]
    instrument_type: Field<String>,
}

impl ChartMeta {
    /// The last price when it is positive.
    fn market_price(&self) -> Result<Option<Decimal>, AnswerError> {
        let price = self.price.clone().needed(
            PROVIDER,
            "chart.result[0].meta: missing field `regularMarketPrice`",
        )?;
        Ok(price.map(|p| p.0).filter(|p| *p > Decimal::ZERO))
    }

    /// The trading currency when Yahoo named a non-blank one.
    fn optional_currency(&self) -> Option<&str> {
        match &self.currency {
            Field::Given(Some(currency)) => {
                let trimmed = currency.trim();
                (!trimmed.is_empty()).then_some(trimmed)
            }
            Field::LeftOut | Field::Given(None) => None,
        }
    }

    /// The trading currency required to price a non-empty quote or series.
    fn required_currency(&self) -> Result<&str, AnswerError> {
        match &self.currency {
            Field::LeftOut => Err(answer::unexpected(
                PROVIDER,
                "chart.result[0].meta: missing field `currency`",
            )),
            Field::Given(Some(currency)) => {
                let trimmed = currency.trim();
                if trimmed.is_empty() {
                    Err(answer::unexpected(
                        PROVIDER,
                        "chart.result[0].meta.currency: unexpected value",
                    ))
                } else {
                    Ok(trimmed)
                }
            }
            Field::Given(None) => Err(answer::unexpected(
                PROVIDER,
                "chart.result[0].meta.currency: unexpected value",
            )),
        }
    }
}

/// The time of a bar and its close, None where Yahoo has a null.
type Bar = (Option<i64>, Option<Decimal>);

impl ChartResult {
    /// The times of the chart, each with its close. Times without closes, or closes without
    /// times, are a renamed field.
    fn series(
        timestamp: Option<Vec<Row<Option<i64>>>>,
        indicators: Option<Indicators>,
    ) -> Result<Vec<Bar>, AnswerError> {
        let timestamps = timestamp.unwrap_or_default();
        let closes = indicators
            .and_then(|i| i.quote)
            .and_then(|quote| quote.into_iter().next().flatten())
            .and_then(|q| q.close)
            .unwrap_or_default();
        let missing = match (timestamps.is_empty(), closes.is_empty()) {
            (true, false) => Some("chart.result[0]: missing field `timestamp`"),
            (false, true) => Some("chart.result[0].indicators.quote[0]: missing field `close`"),
            _ => None,
        };
        if let Some(place) = missing {
            return Err(answer::unexpected(PROVIDER, place));
        }
        let timestamps = answer::rows_in_place(PROVIDER, "chart.result[0].timestamp", timestamps)?;
        let closes = answer::rows_in_place(
            PROVIDER,
            "chart.result[0].indicators.quote[0].close",
            closes,
        )?;
        Ok(timestamps
            .into_iter()
            .zip(closes)
            .map(|(at, close)| (at.flatten(), close.flatten().map(|c| c.0)))
            .collect())
    }
}

#[derive(Deserialize)]
struct Indicators {
    quote: Option<Vec<Option<SeriesQuote>>>,
}

#[derive(Deserialize)]
struct SeriesQuote {
    close: Option<Vec<Row<Option<Double>>>>,
}

#[derive(Deserialize)]
struct Events {
    #[serde(default)]
    dividends: Field<BTreeMap<String, Row<DividendEvent>>>,
}

#[derive(Deserialize)]
struct DividendEvent {
    amount: Double,
    date: i64,
}

#[derive(Deserialize)]
struct SearchAnswer {
    quotes: Vec<Row<SearchQuote>>,
}

/// A search match. One Yahoo does not index itself (a private company) has no symbol.
#[derive(Deserialize)]
struct SearchQuote {
    #[serde(rename = "isYahooFinance")]
    indexed: bool,
    symbol: Option<String>,
    #[serde(rename = "quoteType")]
    quote_type: Option<String>,
    sector: Option<String>,
    longname: Option<String>,
    shortname: Option<String>,
}

/// What Spring's URI template encoding escapes in a path variable.
pub(crate) const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');
/// A query value: everything but the unreserved characters.
pub(crate) const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// A rate or a miss, and when it was read.
type CachedRate = (Option<Decimal>, DateTime<Utc>);

/// What Yahoo knows about a ticker's dividends: an empty list means the symbol pays nothing.
/// Amounts are in currency, not euros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DividendHistory {
    pub currency: Option<String>,
    pub events: Vec<DividendPoint>,
}

/// One ex-date and its cash amount in the history's currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DividendPoint {
    pub ex_date: NaiveDate,
    pub amount: Decimal,
}

/// What a quote probe can conclude; Unavailable is "cannot tell", never "no".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteProbe {
    Quoted,
    UnknownSymbol,
    Unavailable,
}

/// A symbol Yahoo carries, with the name it displays for it (SymbolCatalogPort.SymbolMatch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolMatch {
    pub symbol: String,
    pub name: Option<String>,
}

/// A listing's last price in its own trading currency, as Yahoo reports it (ListingQuote).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingQuote {
    pub price: Decimal,
    pub currency: Option<String>,
    pub as_of: Option<NaiveDate>,
}

#[derive(Clone, Debug)]
enum FxFlight {
    Pending,
    Done(Option<Decimal>),
    RateLimited(Option<String>),
    Cancelled,
}

struct FxFlightGuard<'a> {
    map: &'a Mutex<HashMap<String, watch::Sender<FxFlight>>>,
    currency: String,
    tx: Option<watch::Sender<FxFlight>>,
}

impl FxFlightGuard<'_> {
    fn complete(mut self, state: FxFlight) {
        let mut map = self
            .map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(&self.currency);
        if let Some(tx) = self.tx.take() {
            drop(tx.send(state));
        }
    }
}

impl Drop for FxFlightGuard<'_> {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let mut map = self
                .map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.remove(&self.currency);
            drop(tx.send(FxFlight::Cancelled));
        }
    }
}

/// The instance's Yahoo Finance client (state.market.yahoo()).
#[derive(Debug)]
pub struct YahooFinance {
    http: reqwest::Client,
    base_url: String,
    cooldown: Arc<YahooCooldown>,
    clock: AppClock,
    fx_cache: Mutex<HashMap<String, CachedRate>>,
    fx_in_flight: Mutex<HashMap<String, watch::Sender<FxFlight>>>,
}

impl YahooFinance {
    pub fn new(
        http: reqwest::Client,
        base_url: &str,
        cooldown: Arc<YahooCooldown>,
        clock: AppClock,
    ) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            cooldown,
            clock,
            fx_cache: Mutex::new(HashMap::new()),
            fx_in_flight: Mutex::new(HashMap::new()),
        }
    }

    /// The cooldown this client arms on a 429.
    pub fn cooldown(&self) -> &Arc<YahooCooldown> {
        &self.cooldown
    }

    /// Whether the ticker is a symbol Yahoo can be asked for: not a coin CoinGecko prices, not an
    /// ISIN, and within the chart endpoint's symbol syntax.
    pub fn supports(ticker: &str) -> bool {
        if ticker.trim().is_empty() {
            return false;
        }
        let upper = ticker.to_uppercase();
        if CRYPTO_TICKERS.contains(&upper.as_str()) {
            return false;
        }
        if providers::is_fund_code(&upper) {
            return false;
        }
        if upper.chars().count() == 12 && ISIN_SHAPE.is_match(&upper) {
            return false;
        }
        SYMBOL.is_match(&upper)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path_and_query: &str,
        timeout: Duration,
    ) -> Result<T, AnswerError> {
        let response = self
            .http
            .get(format!("{}{path_and_query}", self.base_url))
            .header("Accept", "application/json")
            .header("User-Agent", "Mozilla/5.0")
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| AnswerError::Network(transport_message(&e)))?;
        answer::read(PROVIDER, response, MAX_RESPONSE_BYTES).await
    }

    /// The first chart result, None when Yahoo has nothing for the symbol.
    async fn fetch_chart(
        &self,
        symbol: &str,
        query: &str,
        timeout: Duration,
    ) -> Result<Option<ChartResult>, AnswerError> {
        let path = format!(
            "/v8/finance/chart/{}?{query}",
            utf8_percent_encode(symbol, PATH_SEGMENT)
        );
        let ChartAnswer { chart } = self.get(&path, timeout).await?;
        if let Some(error) = chart.error {
            return match answer::refused(&error) {
                // What Yahoo writes in its 404 for a symbol it does not know.
                AnswerError::Refused(code) if code == "Not Found" => Ok(None),
                refused => Err(refused),
            };
        }
        Ok(chart.result.and_then(|r| r.into_iter().next()).flatten())
    }

    /// getPricesEur: EUR prices of the supported tickers, up to `PRICE_LOOKUPS_IN_FLIGHT`
    /// chart calls in flight at once. A failure is a missing price; a 429 arms the shared
    /// cooldown (which `prices_eur` never reads on entry so logo lookups cannot block prices)
    /// and stops dispatching the remaining tickers in this batch.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn prices_eur(&self, tickers: &BTreeSet<String>) -> HashMap<String, Decimal> {
        let supported: Vec<String> = tickers
            .iter()
            .filter(|t| Self::supports(t))
            .map(|t| t.to_uppercase())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut result = HashMap::new();
        if supported.is_empty() {
            return result;
        }
        let rate_limited = AtomicBool::new(false);
        let mut fetches = stream::iter(supported)
            .map(|ticker| {
                let rate_limited = &rate_limited;
                async move {
                    if rate_limited.load(Ordering::Acquire) {
                        return (ticker, None, false);
                    }
                    match self.single_price(&ticker).await {
                        Ok(price) => (ticker, price, false),
                        Err(e) => {
                            let is_429 = if let AnswerError::RateLimited { retry_after, .. } = &e {
                                self.cooldown.arm(retry_after.as_deref());
                                rate_limited.store(true, Ordering::Release);
                                true
                            } else {
                                false
                            };
                            tracing::warn!(
                                "Yahoo Finance price fetch failed for {}: {e}",
                                safe(&ticker)
                            );
                            (ticker, None, is_429)
                        }
                    }
                }
            })
            .buffer_unordered(PRICE_LOOKUPS_IN_FLIGHT);
        while let Some((ticker, price, is_429)) = fetches.next().await {
            if let Some(price) = price {
                result.insert(ticker, price);
            }
            if is_429 || rate_limited.load(Ordering::Acquire) {
                break;
            }
        }
        result
    }

    async fn single_price(&self, ticker: &str) -> Result<Option<Decimal>, AnswerError> {
        let Some(chart) = self
            .fetch_chart(ticker, "range=1d&interval=1d", TIMEOUT)
            .await?
        else {
            return Ok(None);
        };
        let Some(price) = chart.meta.market_price()? else {
            return Ok(None);
        };
        let currency = chart.meta.required_currency()?;
        if let Some(rate) = self.fx_rate_to_eur_checked(currency).await? {
            Ok(Some(price * rate))
        } else {
            tracing::warn!(
                "Skipping a price in {}: FX rate unavailable",
                safe(currency)
            );
            Ok(None)
        }
    }

    /// fetchDividendHistory: the dividends Yahoo published over the last two years, by ex-date.
    /// An unreadable event is an error: a partial list is no history. A failed call, 429 included, is an
    /// error, and a 429 arms the cooldown so a weekly pass stops instead of asking forty times.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn fetch_dividend_history(
        &self,
        ticker: &str,
    ) -> Result<DividendHistory, AnswerError> {
        let chart = match self
            .fetch_chart(ticker, "range=2y&interval=1mo&events=div", SERIES_TIMEOUT)
            .await
        {
            Ok(chart) => chart,
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                return Err(e);
            }
        };
        let Some(chart) = chart else {
            return Ok(DividendHistory {
                currency: None,
                events: Vec::new(),
            });
        };
        let currency = chart.meta.optional_currency().map(str::to_owned);
        let mut events = Vec::new();
        if let Some(Events { dividends }) = chart.events {
            // Only dividends were asked for, so nothing else explains events without them.
            let dividends = dividends
                .needed(
                    PROVIDER,
                    "chart.result[0].events: missing field `dividends`",
                )?
                .unwrap_or_default();
            let place = "chart.result[0].events.dividends";
            let published = dividends.len();
            let dividends = answer::keyed_rows(PROVIDER, place, dividends)?;
            // The caller drops the stored dividends this list does not have.
            if dividends.len() < published {
                return Err(AnswerError::Shape(place.to_owned()));
            }
            for DividendEvent { amount, date } in dividends.into_values() {
                let amount = amount.0;
                if amount <= Decimal::ZERO || date <= 0 {
                    continue;
                }
                // allowed(local-day): epoch seconds read in UTC: a midnight-UTC ex-date must not move a day back.
                let Some(ex_date) = DateTime::from_timestamp(date, 0).map(|t| t.date_naive())
                else {
                    continue;
                };
                events.push(DividendPoint { ex_date, amount });
            }
        }
        events.sort_by_key(|p| p.ex_date);
        if events.len() > MAX_DIVIDEND_EVENTS {
            events.drain(..events.len() - MAX_DIVIDEND_EVENTS);
        }
        Ok(DividendHistory { currency, events })
    }

    /// hasQuote: whether Yahoo quotes the ticker; false on any failure.
    pub async fn has_quote(&self, ticker: &str) -> bool {
        Self::supports(ticker) && self.probe_quote(ticker).await == QuoteProbe::Quoted
    }

    /// probeQuote: Quoted, UnknownSymbol (404 or an empty chart) or Unavailable (could not ask,
    /// or no positive price). Nothing is sent while the cooldown is active; no supports() gate.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn probe_quote(&self, ticker: &str) -> QuoteProbe {
        if self.cooldown.active() {
            return QuoteProbe::Unavailable;
        }
        match self
            .fetch_chart(ticker, "range=1d&interval=1d", VERIFY_TIMEOUT)
            .await
        {
            Ok(None) | Err(AnswerError::Http(404)) => QuoteProbe::UnknownSymbol,
            Ok(Some(chart)) => match chart.meta.market_price() {
                Ok(Some(_)) => QuoteProbe::Quoted,
                Ok(None) | Err(_) => QuoteProbe::Unavailable,
            },
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!("Yahoo quote probe failed for {}: {e}", safe(ticker));
                QuoteProbe::Unavailable
            }
        }
    }

    async fn search(&self, query: &str) -> Result<Vec<SearchQuote>, AnswerError> {
        let path = format!(
            "/v1/finance/search?q={}&quotesCount=6&newsCount=0&listsCount=0&enableFuzzyQuery=false",
            utf8_percent_encode(query, QUERY_VALUE)
        );
        let SearchAnswer { quotes } = self.get(&path, VERIFY_TIMEOUT).await?;
        let quotes = answer::rows(PROVIDER, "quotes", quotes)?;
        let mut indexed = quotes.iter().filter(|q| q.indexed).peekable();
        if indexed.peek().is_some() && indexed.all(|q| q.symbol.is_none() || q.quote_type.is_none())
        {
            return Err(answer::unexpected(
                PROVIDER,
                "quotes[]: missing field `symbol` or `quoteType`",
            ));
        }
        Ok(quotes)
    }

    /// searchSymbols: Yahoo's own matches for a query (an ISIN), in its relevance order, limited
    /// to entries it indexes itself and symbols this client can request. Empty on failure, and
    /// while the cooldown is armed (nothing is sent); a 429 arms it, as for the quote probe.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn search_symbols(&self, query: &str) -> Vec<SymbolMatch> {
        if query.trim().is_empty() || self.cooldown.active() {
            return Vec::new();
        }
        let quotes = match self.search(query).await {
            Ok(quotes) => quotes,
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!("Yahoo symbol search failed for {}: {e}", safe(query));
                return Vec::new();
            }
        };
        quotes
            .into_iter()
            .filter(|q| q.indexed)
            .filter_map(|q| {
                let symbol = q.symbol.filter(|symbol| Self::supports(symbol))?;
                Some(SymbolMatch {
                    symbol: symbol.to_uppercase(),
                    name: q.longname.or(q.shortname),
                })
            })
            .collect()
    }

    /// listingQuote: the last price of `symbol` in its own trading currency. Unlike `prices_eur`
    /// the currency is returned rather than converted away, so a caller can check that a listing
    /// trades in the currency it expects before trusting it. `Ok(None)` when Yahoo has no data
    /// or does not know the symbol, `Err` when it did not answer; a 429 arms the cooldown.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn listing_quote(&self, symbol: &str) -> Result<Option<ListingQuote>, AnswerError> {
        if !Self::supports(symbol) {
            return Ok(None);
        }
        let chart = match self
            .fetch_chart(symbol, "range=1d&interval=1d", VERIFY_TIMEOUT)
            .await
        {
            Ok(Some(chart)) => chart,
            Ok(None) => return Ok(None),
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                if matches!(e, AnswerError::Http(404)) {
                    return Ok(None);
                }
                tracing::debug!("Yahoo listing quote failed for {}: {e}", safe(symbol));
                return Err(e);
            }
        };
        let Some(price) = chart.meta.market_price()? else {
            return Ok(None);
        };
        let zone = self.clock.zone();
        let as_of = ChartResult::series(chart.timestamp, chart.indicators)?
            .last()
            .and_then(|(at, _)| *at)
            .and_then(|epoch| DateTime::from_timestamp(epoch, 0))
            .map(|at| at.with_timezone(&zone).date_naive());
        Ok(Some(ListingQuote {
            price,
            currency: chart.meta.optional_currency().map(str::to_owned),
            as_of,
        }))
    }

    /// EquityProfileProvider.fetch: the sector key (Yahoo's taxonomy, lower-cased and
    /// underscored) of the search quote whose symbol is the ticker itself, never quotes[0].
    /// For a line held under its ISIN, the sector of the listing Yahoo indexes under that ISIN.
    /// The caller builds EquityProfile(sector, null, "Yahoo Finance", false) from it.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn equity_sector(&self, ticker: &str) -> Option<String> {
        let quotes = if let Some(isin) = normalize_isin(ticker) {
            self.isin_listings(&isin).await?
        } else {
            if !Self::supports(ticker) {
                return None;
            }
            let mut quotes = self.profile_search(ticker).await?;
            quotes.retain(|q| {
                q.symbol
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(ticker))
            });
            quotes
        };
        listing_sector(&quotes).map(sector_key)
    }

    /// What Yahoo indexes under an ISIN, for a line held under its ISIN (the chart endpoint
    /// `instrument_type` reads takes no ISIN): the security's instrument type ("EQUITY", "ETF",
    /// "MUTUALFUND"...) and the sector key its listings carry, read from one answer. Yahoo files
    /// an exchange-traded commodity or note as a share on some exchanges, so a fund on any listing
    /// is a fund, and "EQUITY" is believed only when a listing carries the sector a share's has.
    /// None when `isin` is not one, on failure, without a match or when nothing says what the
    /// security is.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn isin_listing(&self, isin: &str) -> Option<(String, Option<String>)> {
        let listings = self.isin_listings(isin).await?;
        let kinds: Vec<&str> = listings
            .iter()
            .filter_map(|q| q.quote_type.as_deref())
            .map(str::trim)
            .filter(|kind| !kind.is_empty())
            .collect();
        let kind = kinds
            .iter()
            .find(|kind| {
                ["ETF", "MUTUALFUND"]
                    .iter()
                    .any(|f| kind.eq_ignore_ascii_case(f))
            })
            .or(kinds.first())?;
        let sector = listing_sector(&listings).map(sector_key);
        if kind.eq_ignore_ascii_case("EQUITY") && sector.is_none() {
            return None;
        }
        Some(((*kind).to_owned(), sector))
    }

    /// The quotes Yahoo indexes itself under an ISIN, in its relevance order: an ISIN names one
    /// security, so each of them is a listing of it. None when `isin` is not one (its check digit
    /// included: a 12-character symbol is not searched as an ISIN) or the search failed.
    async fn isin_listings(&self, isin: &str) -> Option<Vec<SearchQuote>> {
        let isin = normalize_isin(isin)?;
        let mut quotes = self.profile_search(&isin).await?;
        quotes.retain(|q| q.indexed);
        Some(quotes)
    }

    /// `search` for a profile lookup: None on failure, a 429 arming the cooldown.
    async fn profile_search(&self, query: &str) -> Option<Vec<SearchQuote>> {
        match self.search(query).await {
            Ok(quotes) => Some(quotes),
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!("Yahoo equity profile fetch failed for {}: {e}", safe(query));
                None
            }
        }
    }

    /// getInstrumentType: "ETF", "EQUITY", "MUTUALFUND"... from the chart meta; None when
    /// unavailable.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn instrument_type(&self, ticker: &str) -> Option<String> {
        if !Self::supports(ticker) {
            return None;
        }
        match self
            .fetch_chart(ticker, "range=1d&interval=1d", TIMEOUT)
            .await
        {
            Ok(chart) => chart?
                .meta
                .instrument_type
                .needed(
                    PROVIDER,
                    "chart.result[0].meta: missing field `instrumentType`",
                )
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty()),
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!(
                    "Yahoo instrumentType fetch failed for {}: {e}",
                    safe(ticker)
                );
                None
            }
        }
    }

    /// getFxRateToEur: EUR per unit of the currency. One for EUR; GBp and GBX are GBP/100 at
    /// scale 10 half-up; None for a blank currency or when the pair cannot be read.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn fx_rate_to_eur(&self, currency: &str) -> Option<Decimal> {
        self.fx_rate_to_eur_checked(currency).await.ok().flatten()
    }

    async fn fx_rate_to_eur_checked(&self, currency: &str) -> Result<Option<Decimal>, AnswerError> {
        let currency = currency.trim();
        if currency.is_empty() {
            return Ok(None);
        }
        if currency.eq_ignore_ascii_case("EUR") {
            return Ok(Some(Decimal::ONE));
        }
        if currency == "GBp" || currency.eq_ignore_ascii_case("GBX") {
            let Some(gbp) = self.cached_fx_checked("GBP").await? else {
                return Ok(None);
            };
            return Ok(Some(divide(gbp, Decimal::from(100), 10, HALF_UP)));
        }
        self.cached_fx_checked(&currency.to_uppercase()).await
    }

    fn store_fx_cache(&self, upper: &str, rate: Option<Decimal>) -> Option<Decimal> {
        let fetched_at = self.clock.now();
        let mut cache = self
            .fx_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Never let a late miss overwrite a fresh hit written by a concurrent caller.
        if rate.is_none()
            && let Some((Some(existing), at)) = cache.get(upper)
            && fetched_at < *at + FX_CACHE_TTL
        {
            return Some(*existing);
        }
        cache.insert(upper.to_owned(), (rate, fetched_at));
        rate
    }

    async fn cached_fx_checked(&self, upper: &str) -> Result<Option<Decimal>, AnswerError> {
        loop {
            let role = {
                // Lock order is strictly `fx_in_flight` -> `fx_cache`.
                let mut flights = self
                    .fx_in_flight
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(tx) = flights.get(upper) {
                    Err(tx.subscribe())
                } else {
                    let now = self.clock.now();
                    let cached = {
                        let cache = self
                            .fx_cache
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        cache.get(upper).and_then(|(rate, at)| {
                            let ttl = if rate.is_some() {
                                FX_CACHE_TTL
                            } else {
                                FX_MISS_CACHE_TTL
                            };
                            (now < *at + ttl).then_some(*rate)
                        })
                    };
                    if let Some(rate) = cached {
                        return Ok(rate);
                    }
                    let (tx, _rx) = watch::channel(FxFlight::Pending);
                    flights.insert(upper.to_owned(), tx.clone());
                    Ok(tx)
                }
            };

            let tx = match role {
                Ok(tx) => tx,
                Err(mut rx) => {
                    let state = rx
                        .wait_for(|s| !matches!(s, FxFlight::Pending))
                        .await
                        .map_or(FxFlight::Cancelled, |s| s.clone());
                    match state {
                        FxFlight::Done(rate) => return Ok(rate),
                        FxFlight::RateLimited(retry_after) => {
                            return Err(AnswerError::RateLimited {
                                status: 429,
                                retry_after,
                            });
                        }
                        FxFlight::Cancelled | FxFlight::Pending => continue,
                    }
                }
            };

            let guard = FxFlightGuard {
                map: &self.fx_in_flight,
                currency: upper.to_owned(),
                tx: Some(tx),
            };
            match self.fetch_fx_rate(upper).await {
                Ok(rate) => {
                    let stored = self.store_fx_cache(upper, rate);
                    guard.complete(FxFlight::Done(stored));
                    return Ok(stored);
                }
                Err(AnswerError::RateLimited { retry_after, .. }) => {
                    // Cache the miss for `FX_MISS_CACHE_TTL` so follow-up calls (e.g.
                    // `close_series_eur`) do not keep hitting the rate-limited FX pair, while
                    // still propagating 429 so `prices_eur` bails out early.
                    let _ = self.store_fx_cache(upper, None);
                    guard.complete(FxFlight::RateLimited(retry_after.clone()));
                    return Err(AnswerError::RateLimited {
                        status: 429,
                        retry_after,
                    });
                }
                Err(e) => {
                    guard.complete(FxFlight::Done(None));
                    return Err(e);
                }
            }
        }
    }

    async fn fetch_fx_rate(&self, currency: &str) -> Result<Option<Decimal>, AnswerError> {
        let pair = format!("{currency}EUR=X");
        match self
            .fetch_chart(&pair, "range=1d&interval=1d", TIMEOUT)
            .await
        {
            Ok(Some(chart)) => Ok(chart.meta.market_price().ok().flatten()),
            Ok(None) => Ok(None),
            Err(e) => {
                if let AnswerError::RateLimited { retry_after, .. } = &e {
                    self.cooldown.arm(retry_after.as_deref());
                    tracing::warn!("FX fetch rate-limited for {pair}: {e}");
                    return Err(e);
                }
                tracing::debug!("FX fetch failed for {pair}: {e}");
                Ok(None)
            }
        }
    }

    /// The chart's close series in EUR (today's rate for every point), scale 8 half-up; empty when
    /// the FX rate is unavailable.
    async fn close_series_eur<K: PartialEq>(
        &self,
        chart: Option<ChartResult>,
        ticker: &str,
        series_name: &str,
        key_of: impl Fn(i64) -> Option<K>,
        in_range: impl Fn(&K) -> bool,
    ) -> Result<Vec<(K, Decimal)>, AnswerError> {
        let Some(chart) = chart else {
            return Ok(Vec::new());
        };
        let series = ChartResult::series(chart.timestamp, chart.indicators)?;
        let mut points = Vec::new();
        for (timestamp, close) in series {
            let Some(close) = close.filter(|c| *c > Decimal::ZERO) else {
                continue;
            };
            let Some(key) = timestamp.and_then(&key_of) else {
                continue;
            };
            if in_range(&key) {
                points.push((key, close));
            }
        }
        if points.is_empty() {
            return Ok(Vec::new());
        }
        let currency = chart.meta.required_currency()?;
        let Some(fx) = self.fx_rate_to_eur_checked(currency).await? else {
            tracing::warn!(
                "Skipping {series_name} series for {}: FX rate unavailable for {}",
                safe(ticker),
                safe(currency)
            );
            return Ok(Vec::new());
        };
        let mut prices = Vec::new();
        for (key, close) in points {
            num::put(&mut prices, key, set_scale(close * fx, 8, HALF_UP));
        }
        Ok(prices)
    }

    /// getIntradayPricesEur: hourly closes of the last day within [from, to], in local time.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn intraday_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Vec<(NaiveDateTime, Decimal)> {
        if !Self::supports(ticker) {
            return Vec::new();
        }
        let zone = self.clock.zone();
        let closes = match self
            .fetch_chart(ticker, "range=1d&interval=1h", SERIES_TIMEOUT)
            .await
        {
            Ok(chart) => {
                self.close_series_eur(
                    chart,
                    ticker,
                    "intraday",
                    |epoch| {
                        DateTime::from_timestamp(epoch, 0)
                            .map(|t| t.with_timezone(&zone).naive_local())
                    },
                    |at| *at >= from && *at <= to,
                )
                .await
            }
            Err(e) => Err(e),
        };
        closes.unwrap_or_else(|e| {
            tracing::warn!(
                "Yahoo intraday price fetch failed for {}: {e}",
                safe(ticker)
            );
            Vec::new()
        })
    }

    /// getHistoricalPricesEur: daily closes within [from, to], from the smallest Yahoo range that
    /// covers them.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn historical_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Vec<(NaiveDate, Decimal)> {
        self.closes_eur(ticker, None, from, to)
            .await
            .unwrap_or_default()
    }

    /// `historical_prices_eur` of a listing that must trade in `reference`: None when the answer
    /// is in another currency, or names none.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "yahoo"))]
    pub async fn listing_history_eur(
        &self,
        symbol: &str,
        reference: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Option<Vec<(NaiveDate, Decimal)>> {
        self.closes_eur(symbol, Some(reference), from, to).await
    }

    async fn closes_eur(
        &self,
        ticker: &str,
        reference: Option<&str>,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Option<Vec<(NaiveDate, Decimal)>> {
        if !Self::supports(ticker) {
            return Some(Vec::new());
        }
        let days = (to - from).num_days() + 1;
        let window = match days {
            ..=7 => "range=5d".to_owned(),
            8..=30 => "range=1mo".to_owned(),
            31..=90 => "range=3mo".to_owned(),
            91..=365 => "range=1y".to_owned(),
            // Named ranges stop at five years. Bound a longer series by local midnights
            // so the day used for each bar matches the application's calendar.
            _ => {
                let zone = self.clock.zone();
                let start = super::history_request_start(from);
                format!(
                    "period1={}&period2={}",
                    super::coingecko::local_start_of_day_epoch(zone, start),
                    super::coingecko::local_start_of_day_epoch(zone, to + chrono::Days::new(1))
                )
            }
        };
        let zone = self.clock.zone();
        let closes = match self
            .fetch_chart(ticker, &format!("{window}&interval=1d"), SERIES_TIMEOUT)
            .await
        {
            Ok(chart) => {
                if let (Some(reference), Some(chart)) = (reference, &chart) {
                    let currency = chart.meta.optional_currency();
                    if !super::isin_prices::trades_in(currency, reference) {
                        tracing::warn!(
                            "Refusing the Yahoo history of {}: quoted in {}, not in {reference}",
                            safe(ticker),
                            safe(currency.unwrap_or("null"))
                        );
                        return None;
                    }
                }
                self.close_series_eur(
                    chart,
                    ticker,
                    "historical",
                    |epoch| {
                        DateTime::from_timestamp(epoch, 0)
                            .map(|t| t.with_timezone(&zone).date_naive())
                    },
                    |date| *date >= from && *date <= to,
                )
                .await
            }
            Err(e) => Err(e),
        };
        Some(closes.unwrap_or_else(|e| {
            tracing::warn!(
                "Yahoo historical price fetch failed for {}: {e}",
                safe(ticker)
            );
            Vec::new()
        }))
    }
}

/// An upstream failure as a log line, without the URL (it can carry a user's ticker list).
pub(crate) fn transport_message(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "timed out".to_owned()
    } else if error.is_connect() {
        "could not connect".to_owned()
    } else {
        "request failed".to_owned()
    }
}

/// LogSanitizer.safe: control characters out of user data before it reaches a log line.
pub(crate) fn safe(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect()
}
