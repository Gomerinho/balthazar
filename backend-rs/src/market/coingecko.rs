//! CoinGeckoPriceProvider + CryptoAssetRegistry: spot EUR prices, daily & intraday history,
//! coin logo URLs, and dominance-gated symbol learning over CoinGecko's public API.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::db::Db;
use crate::http::body::MAX_RESPONSE_BYTES;
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::answer::{self, AnswerError, Exact, Row, nullable};
use super::cooldown::YahooCooldown;
use super::num::put;
use super::yahoo::{QUERY_VALUE, safe, transport_message};
use crate::clock::AppClock;
use crate::ledger::decimal::{HALF_UP, divide, set_scale};

const PROVIDER: &str = "CoinGecko";
const TIMEOUT: Duration = Duration::from_secs(10);
const HISTORY_TIMEOUT: Duration = Duration::from_secs(15);
const SYMBOL_LOOKUP_PAGE: usize = 250;
const SYMBOL_LOOKUP_MAX_PAGES: usize = 4;
const SYMBOL_LOOKUP_BATCH: usize = 50;
const DOMINANCE_RATIO: Decimal = Decimal::TEN;
/// CoinGecko's free public v3 API rejects `market_chart/range` queries older than 365 days with
/// HTTP 401 (error 10012). Keep a 24 h margin (364 days) for clock skew, leap years, and local
/// midnight offsets so a 12-month startup backfill never trips the cutoff.
const PUBLIC_HISTORY_MAX_LOOKBACK_SECS: i64 = 364 * 86_400;
/// Coin logos rarely change; cache hits for 6 hours and explicit misses for 5 minutes so
/// repeated holdings/positions polls do not hammer `/coins/markets`.
const LOGO_CACHE_TTL: chrono::Duration = chrono::Duration::hours(6);
const LOGO_MISS_CACHE_TTL: chrono::Duration = chrono::Duration::minutes(5);

/// A CoinGecko coin id and display name stored in crypto_asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coin {
    pub id: String,
    pub name: String,
}

/// Outcome of resolve_by_symbol: `answered` is false if CoinGecko could not be asked (cooldown,
/// outage, timeout, or crowded pages) so undecided tickers are retried soon rather than remembered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub accepted: BTreeMap<String, Coin>,
    pub answered: bool,
}

/// A coin of /coins/markets, for its logo.
#[derive(Deserialize)]
struct CoinImage {
    id: String,
    #[serde(deserialize_with = "nullable")]
    image: Option<String>,
}

/// A coin of /coins/markets, for the symbol lookup. One nobody trades has a null rank and market
/// cap.
#[derive(Debug, Deserialize)]
struct MarketEntry {
    id: String,
    symbol: String,
    /// Only shown, so whatever it is does not make the coin unreadable.
    #[serde(default)]
    name: Value,
    #[serde(rename = "market_cap_rank", deserialize_with = "nullable")]
    rank: Option<i64>,
    #[serde(deserialize_with = "nullable")]
    market_cap: Option<Exact>,
}

impl MarketEntry {
    fn cap(&self) -> Option<Decimal> {
        self.market_cap.map(|cap| cap.0)
    }
}

/// /coins/{id}/market_chart/range: each point is a time in milliseconds and a price.
#[derive(Deserialize)]
struct MarketChart {
    prices: Vec<Row<(i64, Option<Exact>)>>,
}

type CachedLogo = (Option<String>, DateTime<Utc>);

pub struct CoinGecko {
    http: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
    db: Db,
    clock: AppClock,
    /// Armed by a 429; while active nothing is asked. Observed on 2026-08-01: CoinGecko counts the
    /// calls it rejects, so asking again kept the refusal going for two hours.
    cooldown: Arc<YahooCooldown>,
    /// Per-CoinGecko-id logo URL cache (hit for 6 h, explicit miss for 5 min).
    logo_cache: Mutex<HashMap<String, CachedLogo>>,
}

impl CoinGecko {
    pub fn new(
        http: reqwest::Client,
        base_url: &str,
        db: Db,
        clock: AppClock,
        cooldown: Arc<YahooCooldown>,
    ) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            api_key: None,
            db,
            clock,
            cooldown,
            logo_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_api_key(mut self, api_key: Option<String>) -> Self {
        self.api_key = api_key
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty());
        self
    }

    /// The registry's display name of a known coin (BTC to "Bitcoin").
    pub async fn display_name(&self, ticker: &str) -> crate::db::Result<Option<String>> {
        crate::db::query_scalar::<String>(crate::db::sql!(
            "SELECT name FROM crypto_asset WHERE upper(ticker) = upper(?1)"
        ))
        .bind(ticker)
        .fetch_optional(&self.db)
        .await
    }

    /// The CoinGecko ids of the upper-cased tickers the registry knows.
    pub async fn coin_ids(&self, tickers: &BTreeSet<String>) -> HashMap<String, String> {
        if tickers.is_empty() {
            return HashMap::new();
        }
        let tickers: Vec<&str> = tickers.iter().map(String::as_str).collect();
        let rows: Result<Vec<(String, String)>, _> =
            crate::db::query_as::<(String, String)>(crate::db::sql!(
                "SELECT upper(ticker), coingecko_id FROM crypto_asset WHERE upper(ticker) IN (SELECT value FROM json_each(?1))"
            ))
            .bind(tickers.as_slice())
            .fetch_all(&self.db)
            .await;
        match rows {
            Ok(rows) => rows.into_iter().collect(),
            Err(e) => {
                tracing::warn!("Could not read the crypto registry: {e}");
                HashMap::new()
            }
        }
    }

    async fn coin_id(&self, ticker: &str) -> crate::db::Result<Option<String>> {
        crate::db::query_scalar::<String>(crate::db::sql!(
            "SELECT coingecko_id FROM crypto_asset WHERE upper(ticker) = upper(?1)"
        ))
        .bind(ticker)
        .fetch_optional(&self.db)
        .await
    }

    /// CryptoAssetRegistry.learn: persists a learned coin if absent and drops any Yahoo-era
    /// price_snapshot rows for that ticker in the same transaction.
    pub async fn learn(&self, ticker: &str, id: &str, name: &str) -> crate::db::Result<bool> {
        let ticker = ticker.trim().to_uppercase();
        let mut tx = self.db.begin().await?;
        let inserted = crate::db::query(crate::db::sql!(
            "INSERT INTO crypto_asset (ticker, coingecko_id, name, source) \
             VALUES (?1, ?2, ?3, 'AUTO') ON CONFLICT (ticker) DO NOTHING"
        ))
        .bind(&ticker)
        .bind(id)
        .bind(name)
        .execute(&mut tx)
        .await?;
        if inserted > 0 {
            let dropped = crate::db::query(crate::db::sql!(
                "DELETE FROM price_snapshot WHERE ticker = ?1"
            ))
            .bind(&ticker)
            .execute(&mut tx)
            .await?;
            if dropped > 0 {
                tracing::info!(
                    "Learned crypto ticker {}: dropped {dropped} price snapshots written while it was priced as a stock",
                    safe(&ticker)
                );
            }
        }
        tx.commit().await?;
        Ok(inserted > 0)
    }

    /// getPricesEur over the registry's coins; a failure is no prices, a 429 arms the cooldown.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "coingecko"))]
    pub async fn prices_eur(&self, tickers: &BTreeSet<String>) -> HashMap<String, Decimal> {
        let ids = self.coin_ids(tickers).await;
        if ids.is_empty() || self.cooldown.active() {
            return HashMap::new();
        }
        let joined: BTreeSet<&str> = ids.values().map(String::as_str).collect();
        let joined = joined.into_iter().collect::<Vec<_>>().join(",");
        let url = format!(
            "{}/simple/price?ids={}&vs_currencies=eur",
            self.base_url,
            percent_encoding::utf8_percent_encode(&joined, QUERY_VALUE)
        );
        let Ok(prices) = self.spot_prices(&url).await else {
            return HashMap::new();
        };
        let result: HashMap<String, Decimal> = ids
            .iter()
            .filter_map(|(ticker, id)| Some((ticker.clone(), *prices.get(id)?)))
            .collect();
        let missing: Vec<String> = ids
            .keys()
            .filter(|t| !result.contains_key(*t))
            .map(|t| safe(t))
            .collect();
        if !missing.is_empty() {
            tracing::warn!("CoinGecko had no EUR price for {missing:?}");
        }
        result
    }

    /// /simple/price: the EUR price of each coin id, without the coins CoinGecko has no price for
    /// (an empty object).
    async fn spot_prices(&self, url: &str) -> Result<BTreeMap<String, Decimal>, AnswerError> {
        // Any object reads as coins by id: the error CoinGecko may put there is looked for first.
        let body = self.get(url, TIMEOUT, "spot prices").await?;
        let coins: BTreeMap<String, Row<BTreeMap<String, Option<Exact>>>> =
            answer::decode_value(PROVIDER, body).inspect_err(|e| failed("spot prices", e))?;
        let coins = answer::keyed_rows(PROVIDER, "coins", coins)?;
        if coins
            .values()
            .any(|prices| !prices.is_empty() && !prices.contains_key("eur"))
        {
            return Err(answer::unexpected(PROVIDER, "coins[]: missing field `eur`"));
        }
        Ok(coins
            .into_iter()
            .filter_map(|(id, prices)| Some((id, prices.get("eur").copied()??.0)))
            .collect())
    }

    /// getLogoUrls over the registry's coins (LogoProviderPort), with an in-memory TTL cache
    /// keyed by CoinGecko coin id so repeated holdings/positions reads skip `/coins/markets`.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "coingecko"))]
    pub async fn logo_urls(&self, tickers: &BTreeSet<String>) -> HashMap<String, String> {
        let upper: BTreeSet<String> = tickers.iter().map(|t| t.to_uppercase()).collect();
        let ids = self.coin_ids(&upper).await;
        if ids.is_empty() {
            return HashMap::new();
        }
        let now = self.clock.now();
        let mut result = HashMap::new();
        let mut missing_ids: BTreeSet<String> = BTreeSet::new();
        {
            let cache = self
                .logo_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (ticker, id) in &ids {
                let cached = cache.get(id).and_then(|(url, at)| {
                    let ttl = if url.is_some() {
                        LOGO_CACHE_TTL
                    } else {
                        LOGO_MISS_CACHE_TTL
                    };
                    (now <= *at + ttl).then(|| url.clone())
                });
                match cached {
                    Some(Some(url)) => {
                        result.insert(ticker.clone(), url);
                    }
                    Some(None) => {}
                    None => {
                        missing_ids.insert(id.clone());
                    }
                }
            }
        }
        if missing_ids.is_empty() || self.cooldown.active() {
            return result;
        }
        let joined = missing_ids
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let url = format!(
            "{}/coins/markets?vs_currency=eur&ids={}&per_page={}",
            self.base_url,
            percent_encoding::utf8_percent_encode(&joined, QUERY_VALUE),
            missing_ids.len().max(1)
        );
        let entries = match self.get(&url, TIMEOUT, "logos").await {
            Ok(entries) => answer::rows::<CoinImage>(PROVIDER, "coins", entries),
            Err(e) => Err(e),
        };
        let Ok(entries) = entries else {
            return result;
        };
        let by_id: HashMap<String, String> = entries
            .into_iter()
            .filter_map(|e| Some((e.id, e.image.filter(|s| !s.trim().is_empty())?)))
            .collect();
        let fetched_at = self.clock.now();
        {
            let mut cache = self
                .logo_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in &missing_ids {
                let url = by_id.get(id).cloned();
                if url.is_none()
                    && matches!(cache.get(id), Some((Some(_), at)) if fetched_at <= *at + LOGO_CACHE_TTL)
                {
                    continue;
                }
                cache.insert(id.clone(), (url, fetched_at));
            }
        }
        for (ticker, id) in &ids {
            if let Some(url) = by_id.get(id) {
                result.insert(ticker.clone(), url.clone());
            }
        }
        result
    }

    /// getHistoricalPricesEur: daily closes from /coins/{id}/market_chart/range.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "coingecko"))]
    pub async fn historical_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Vec<(NaiveDate, Decimal)> {
        let zone = self.clock.zone();
        let from_epoch = local_start_of_day_epoch(zone, from);
        let to_epoch = local_start_of_day_epoch(zone, to);
        self.prices_in_range(
            "historical prices",
            ticker,
            from_epoch,
            to_epoch,
            |ms| DateTime::from_timestamp_millis(ms).map(|dt| dt.with_timezone(&zone).date_naive()),
            |d| *d >= from && *d <= to,
        )
        .await
    }

    /// getIntradayPricesEur: hourly prices from /coins/{id}/market_chart/range.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "coingecko"))]
    pub async fn intraday_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Vec<(NaiveDateTime, Decimal)> {
        let zone = self.clock.zone();
        let from_epoch = local_datetime_epoch(zone, from);
        let to_epoch = local_datetime_epoch(zone, to);
        self.prices_in_range(
            "intraday prices",
            ticker,
            from_epoch,
            to_epoch,
            |ms| {
                DateTime::from_timestamp_millis(ms).map(|dt| dt.with_timezone(&zone).naive_local())
            },
            |dt| *dt >= from && *dt <= to,
        )
        .await
    }

    async fn prices_in_range<K: PartialEq>(
        &self,
        operation: &str,
        ticker: &str,
        from_epoch: i64,
        to_epoch: i64,
        key_of: impl Fn(i64) -> Option<K>,
        in_range: impl Fn(&K) -> bool,
    ) -> Vec<(K, Decimal)> {
        let coin_id = match self.coin_id(ticker).await {
            Ok(Some(coin_id)) => coin_id,
            Ok(None) => return Vec::new(),
            Err(e) => {
                tracing::warn!("Could not read the crypto registry: {e}");
                return Vec::new();
            }
        };
        if self.cooldown.active() {
            return Vec::new();
        }
        let Some((from_epoch, to_epoch)) = clamp_public_lookback(
            from_epoch,
            to_epoch,
            self.clock.now().timestamp(),
            self.has_pro_history_access(),
        ) else {
            tracing::debug!(
                "CoinGecko {operation} for {} is outside the 365-day public API window -- skipping",
                safe(ticker)
            );
            return Vec::new();
        };
        let url = format!(
            "{}/coins/{}/market_chart/range?vs_currency=eur&from={from_epoch}&to={to_epoch}",
            self.base_url,
            percent_encoding::utf8_percent_encode(&coin_id, QUERY_VALUE)
        );
        let points = match self
            .get::<MarketChart>(&url, HISTORY_TIMEOUT, operation)
            .await
        {
            Ok(MarketChart { prices }) => answer::rows(PROVIDER, "prices", prices),
            Err(e) => Err(e),
        };
        let Ok(points) = points else {
            return Vec::new();
        };
        let mut series = Vec::new();
        for (ts, price) in points {
            let Some(Exact(price)) = price.filter(|p| p.0 > Decimal::ZERO) else {
                continue;
            };
            if let Some(key) = key_of(ts)
                && in_range(&key)
            {
                put(&mut series, key, set_scale(price, 8, HALF_UP));
            }
        }
        series
    }

    /// resolveBySymbol: looks up candidate tickers by symbol on /coins/markets and returns coins
    /// that pass the market-cap-rank dominance rule.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "coingecko"))]
    pub async fn resolve_by_symbol(&self, tickers: &BTreeSet<String>) -> Resolution {
        let wanted: Vec<String> = tickers
            .iter()
            .map(|t| t.trim().to_uppercase())
            .filter(|t| !t.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if wanted.is_empty() {
            return Resolution {
                accepted: BTreeMap::new(),
                answered: true,
            };
        }
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        let mut accepted = BTreeMap::new();
        for chunk in wanted.chunks(SYMBOL_LOOKUP_BATCH) {
            let Some(found) = self.resolve_group(chunk, deadline).await else {
                return Resolution {
                    accepted,
                    answered: false,
                };
            };
            accepted.extend(found);
        }
        Resolution {
            accepted,
            answered: true,
        }
    }

    async fn resolve_group(
        &self,
        group: &[String],
        deadline: tokio::time::Instant,
    ) -> Option<BTreeMap<String, Coin>> {
        let symbols = group
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(",");
        let mut markets = Vec::new();
        for page in 1..=SYMBOL_LOOKUP_MAX_PAGES {
            if self.cooldown.active() {
                return None;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                tracing::warn!(
                    "CoinGecko symbol lookup ran out of its budget after {} pages -- learning nothing",
                    page - 1
                );
                return None;
            }
            let url = format!(
                "{}/coins/markets?vs_currency=eur&symbols={}&include_tokens=all&order=market_cap_desc&per_page={SYMBOL_LOOKUP_PAGE}&page={page}",
                self.base_url,
                percent_encoding::utf8_percent_encode(&symbols, QUERY_VALUE)
            );
            let batch = self.get(&url, remaining, "symbol lookup").await.ok()?;
            let batch = answer::rows_in_place(PROVIDER, "coins", batch).ok()?;
            // An unreadable coin may be the dominant one: ranked without it, a small coin of the
            // same symbol would be learned in its place.
            let batch: Vec<MarketEntry> = batch.into_iter().collect::<Option<_>>()?;
            let short = batch.len() < SYMBOL_LOOKUP_PAGE;
            let uncapped = ends_uncapped(&batch);
            markets.extend(batch);
            if short || uncapped {
                break;
            }
            if page == SYMBOL_LOOKUP_MAX_PAGES {
                tracing::warn!(
                    "CoinGecko symbol lookup still lists ranked coins after {SYMBOL_LOOKUP_MAX_PAGES} pages -- learning nothing"
                );
                return None;
            }
        }
        let mut accepted = BTreeMap::new();
        for ticker in group {
            let mut ranked: Vec<&MarketEntry> = markets
                .iter()
                .filter(|e| e.rank.is_some() && e.symbol.eq_ignore_ascii_case(ticker))
                .collect();
            ranked.sort_by_key(|e| e.rank.unwrap_or(i64::MAX));
            if let Some(coin) = pick_dominant(ticker, &ranked) {
                accepted.insert(ticker.clone(), coin);
            }
        }
        Some(accepted)
    }

    fn is_pro_host(&self) -> bool {
        url::Url::parse(&self.base_url)
            .ok()
            .and_then(|u| {
                u.host_str()
                    .map(|h| h.eq_ignore_ascii_case("pro-api.coingecko.com"))
            })
            .unwrap_or(false)
    }

    fn has_pro_history_access(&self) -> bool {
        self.api_key.is_some() && self.is_pro_host()
    }

    async fn get<T: DeserializeOwned>(
        &self,
        url: &str,
        timeout: Duration,
        operation: &str,
    ) -> Result<T, AnswerError> {
        let mut req = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .timeout(timeout);
        if let Some(key) = &self.api_key {
            let header = if self.is_pro_host() {
                "x-cg-pro-api-key"
            } else {
                "x-cg-demo-api-key"
            };
            req = req.header(header, key);
        }
        let read = match req.send().await {
            Ok(response) => answer::read(PROVIDER, response, MAX_RESPONSE_BYTES).await,
            Err(e) => Err(AnswerError::Network(transport_message(&e))),
        };
        read.inspect_err(|e| {
            if let AnswerError::RateLimited { retry_after, .. } = e {
                self.cooldown.arm(retry_after.as_deref());
            }
            failed(operation, e);
        })
    }
}

fn failed(operation: &str, error: &AnswerError) {
    tracing::warn!("CoinGecko {operation} failed: {error}");
}

/// Whether the page ends on a coin without a market cap: the ranked ones are all before it.
fn ends_uncapped(page: &[MarketEntry]) -> bool {
    page.last()
        .and_then(MarketEntry::cap)
        .is_none_or(|cap| cap <= Decimal::ZERO)
}

fn pick_dominant(ticker: &str, ranked: &[&MarketEntry]) -> Option<Coin> {
    let top = *ranked.first()?;
    if ranked.len() > 1 {
        let top_cap = top.cap();
        let next_cap = ranked[1].cap();
        match (top_cap, next_cap) {
            (Some(t), Some(n)) if n > Decimal::ZERO && t >= n * DOMINANCE_RATIO => {}
            (Some(t), Some(n)) if n > Decimal::ZERO => {
                let ratio = divide(t, n, 1, HALF_UP);
                tracing::warn!(
                    "CoinGecko symbol {} is ambiguous: {} coins share it and the best ranked is only {}x the next -- not learning it",
                    safe(ticker),
                    ranked.len(),
                    ratio
                );
                return None;
            }
            _ => {
                tracing::warn!(
                    "CoinGecko symbol {} is ambiguous (missing market cap) -- not learning it",
                    safe(ticker)
                );
                return None;
            }
        }
    }
    let id = top.id.clone();
    let name = top
        .name
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(ticker)
        .to_owned();
    tracing::info!(
        "CoinGecko symbol {} resolves to {} ({}), market cap rank {:?}",
        safe(ticker),
        safe(&id),
        safe(&name),
        top.rank
    );
    Some(Coin { id, name })
}

pub(crate) fn local_start_of_day_epoch(zone: chrono_tz::Tz, date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).expect("midnight");
    local_datetime_epoch(zone, naive)
}

fn local_datetime_epoch(zone: chrono_tz::Tz, naive: NaiveDateTime) -> i64 {
    zone.from_local_datetime(&naive)
        .earliest()
        .or_else(|| zone.from_local_datetime(&naive).latest())
        .map_or_else(|| naive.and_utc().timestamp(), |dt| dt.timestamp())
}

/// Clamps `[from_epoch, to_epoch]` to CoinGecko's public v3 365-day lookback window (with a 24 h
/// safety margin) unless a paid Pro API endpoint+key is configured. Returns `None` if the entire
/// requested window falls before the allowed cutoff.
fn clamp_public_lookback(
    from_epoch: i64,
    to_epoch: i64,
    now_epoch: i64,
    has_pro_history: bool,
) -> Option<(i64, i64)> {
    if has_pro_history {
        return (from_epoch <= to_epoch).then_some((from_epoch, to_epoch));
    }
    let min_from = now_epoch.saturating_sub(PUBLIC_HISTORY_MAX_LOOKBACK_SECS);
    let clamped_from = from_epoch.max(min_from);
    (clamped_from <= to_epoch).then_some((clamped_from, to_epoch))
}
