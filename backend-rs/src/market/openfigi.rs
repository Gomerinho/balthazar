//! OpenFigiIsinConverter: an ISIN to the Yahoo symbol that quotes it, through OpenFIGI's mapping
//! API, verified against Yahoo (falling back to Yahoo's own search), cached for the process.
//! A failed OpenFIGI call caches its fallback too; `resolve_fresh` asks again regardless.
//! Trade Republic's crypto pseudo-ISINs (XF000BTC0017) map to the registry's coin.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::answer::{self, AnswerError, Row, nullable};
use super::coingecko::CoinGecko;
use super::prices::ISIN_LOOKUPS_IN_FLIGHT;
use super::yahoo::{YahooFinance, safe, transport_message};
use crate::http::body::MAX_RESPONSE_BYTES;
use crate::ledger::instrument::TickerResult;

const PROVIDER: &str = "OpenFIGI";
const TIMEOUT: Duration = Duration::from_secs(5);
/// What OpenFIGI takes in one request without an API key (and it takes 25 requests a minute).
const JOBS_PER_REQUEST: usize = 10;
const MAX_VERIFIED_CANDIDATES: usize = 3;
const VERIFY_BUDGET: Duration = Duration::from_secs(10);

static ISIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Z]{2}[A-Z0-9]{9}[A-Z0-9]$").expect("regex"));
static SYMBOL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Z0-9][A-Z0-9.-]{0,14}$").expect("regex"));
static TR_CRYPTO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^XF000([A-Z]+)[0-9]+$").expect("regex"));

/// OpenFIGI exchange code to Yahoo suffix.
const EXCHANGE_SUFFIX: &[(&str, &str)] = &[
    ("US", ""),
    ("UN", ""),
    ("UA", ""),
    ("UC", ""),
    ("UD", ""),
    ("UW", ""),
    ("NQ", ""),
    ("NY", ""),
    ("OQ", ""),
    ("PK", ""),
    ("PQ", ""),
    ("GR", ".DE"),
    ("GF", ".DE"),
    ("GD", ".DE"),
    ("GY", ".DE"),
    ("GS", ".DE"),
    ("GM", ".DE"),
    ("GT", ".DE"),
    ("GI", ".DE"),
    ("GH", ".DE"),
    ("GZ", ".DE"),
    ("TH", ".DE"),
    ("QT", ".DE"),
    ("FP", ".PA"),
    ("PA", ".PA"),
    ("NA", ".AS"),
    ("LN", ".L"),
    ("IM", ".MI"),
    ("BR", ".BR"),
    ("SW", ".SW"),
    ("SZ", ".SW"),
    ("SM", ".MC"),
    ("TO", ".TO"),
    ("TV", ".TO"),
    ("JT", ".T"),
    ("HK", ".HK"),
    ("AU", ".AX"),
    ("SG", ".SI"),
    ("IN", ".NS"),
    ("KS", ".KS"),
];
const EU_PREFERRED: [&str; 8] = ["NA", "FP", "GY", "GR", "GF", "LN", "IM", "BR"];
/// ISIN country to the exchange that lists it at home.
const HOME_EXCHANGE: &[(&str, &str)] = &[
    ("US", "US"),
    ("HK", "HK"),
    ("JP", "JT"),
    ("AU", "AU"),
    ("SG", "SG"),
    ("IN", "IN"),
    ("KR", "KS"),
    ("GB", "LN"),
    ("DE", "GY"),
    ("FR", "FP"),
    ("NL", "NA"),
    ("IT", "IM"),
    ("CH", "SW"),
    ("ES", "SM"),
    ("CA", "TO"),
];

pub fn is_isin(value: &str) -> bool {
    let upper = value.trim().to_uppercase();
    upper.chars().count() == 12 && ISIN.is_match(&upper)
}

pub fn is_tr_crypto_isin(value: &str) -> bool {
    !value.trim().is_empty() && TR_CRYPTO.is_match(&value.trim().to_uppercase())
}

pub struct OpenFigi {
    http: reqwest::Client,
    base_url: String,
    yahoo: Arc<YahooFinance>,
    coingecko: Arc<CoinGecko>,
    cache: Mutex<HashMap<String, TickerResult>>,
}

impl OpenFigi {
    pub fn new(
        http: reqwest::Client,
        base_url: &str,
        yahoo: Arc<YahooFinance>,
        coingecko: Arc<CoinGecko>,
    ) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            yahoo,
            coingecko,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// resolve: the quotable ticker and its name, or the ISIN itself when nothing quotes it.
    /// Every answer is cached for the process, the fallback of a failed lookup included, so an
    /// ISIN costs at most one OpenFIGI call: imports and syncs never wait on it twice.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "openfigi"))]
    pub async fn resolve(&self, isin: &str) -> TickerResult {
        let Some(normalized) = normalize(isin) else {
            return blank(isin);
        };
        if let Some(cached) = self.cached(&normalized) {
            return cached;
        }
        let result = match self.lookup(&normalized).await {
            Lookup::Answered(result) | Lookup::Failed(result) => result,
        };
        self.remember(&normalized, &result);
        result
    }

    /// resolve, ahead of time, for the ISINs of a whole file: one OpenFIGI request per
    /// `JOBS_PER_REQUEST`, then the Yahoo checks a few at a time. It caches only what OpenFIGI
    /// answered and stops asking at its first failed request: an ISIN left uncached is for
    /// `resolve` to ask alone.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "openfigi"))]
    pub async fn resolve_ahead(&self, isins: &BTreeSet<String>) {
        let wanted: BTreeSet<String> = isins
            .iter()
            .filter_map(|isin| normalize(isin))
            .filter(|isin| !TR_CRYPTO.is_match(isin) && self.cached(isin).is_none())
            .collect();
        let wanted: Vec<String> = wanted.into_iter().collect();
        // One ISIN is one request either way, and a silent OpenFIGI must not be waited on twice.
        if wanted.len() < 2 {
            return;
        }
        // Built by plain iteration: closures that borrow `self` make the handler's future !Send.
        let batches: Vec<_> = wanted
            .chunks(JOBS_PER_REQUEST)
            .map(|batch| self.fetch_batch(batch))
            .collect();
        stream::iter(batches)
            .buffered(1)
            .take_while(|answer| std::future::ready(answer.is_ok()))
            .flat_map(|answer| stream::iter(answer.unwrap_or_default()))
            .map(|(isin, figi)| self.settle_and_remember(isin, figi))
            .buffer_unordered(ISIN_LOOKUPS_IN_FLIGHT)
            .collect::<()>()
            .await;
    }

    async fn settle_and_remember(&self, isin: String, figi: Option<TickerResult>) {
        let (Lookup::Answered(result) | Lookup::Failed(result)) =
            self.settle(&isin, figi, false).await;
        self.remember(&isin, &result);
    }

    /// resolve, asking OpenFIGI again even when the ISIN is cached: for retries of a lookup
    /// that failed (tracked funds). An answer replaces the cached one; a failed call caches its
    /// fallback only when nothing was cached, and then returns what the cache holds.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "openfigi"))]
    pub async fn resolve_fresh(&self, isin: &str) -> TickerResult {
        let Some(normalized) = normalize(isin) else {
            return blank(isin);
        };
        match self.lookup(&normalized).await {
            Lookup::Answered(result) => {
                self.remember(&normalized, &result);
                result
            }
            Lookup::Failed(fallback) => self
                .cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(normalized)
                .or_insert(fallback)
                .clone(),
        }
    }

    /// resolve, read and written nowhere: the background passes (logos, dividend history) ask
    /// it while Yahoo may pause halfway, and a half-verified answer must never replace the
    /// mapping the syncs and imports rely on. Asks OpenFIGI every time.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "openfigi"))]
    pub async fn resolve_uncached(&self, isin: &str) -> TickerResult {
        let Some(normalized) = normalize(isin) else {
            return blank(isin);
        };
        match self.lookup(&normalized).await {
            Lookup::Answered(result) | Lookup::Failed(result) => result,
        }
    }

    /// The ticker of `normalized`, uncached; `Failed` when OpenFIGI did not answer and nothing
    /// else quotes the ISIN, so the ISIN-as-ticker fallback is no verdict.
    async fn lookup(&self, normalized: &str) -> Lookup {
        if let Some(symbol) = TR_CRYPTO.captures(normalized).map(|c| c[1].to_owned()) {
            match self.coingecko.display_name(&symbol).await {
                Ok(Some(name)) => {
                    return Lookup::Answered(TickerResult {
                        ticker: symbol,
                        name: Some(name),
                    });
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!("Could not read the crypto registry: {e}");
                    return Lookup::Failed(TickerResult {
                        ticker: normalized.to_owned(),
                        name: None,
                    });
                }
            }
            tracing::warn!(
                "TR-native crypto ISIN {normalized} has an unknown symbol, falling back to OpenFIGI"
            );
        }
        let fetched = self.fetch(normalized).await;
        let failed = fetched.is_err();
        self.settle(normalized, fetched.unwrap_or(None), failed)
            .await
    }

    /// OpenFIGI's listing checked against Yahoo, else the ISIN as its own ticker.
    async fn settle(&self, normalized: &str, figi: Option<TickerResult>, failed: bool) -> Lookup {
        if let Some(result) = self.priceable(normalized, figi.clone()).await {
            return Lookup::Answered(result);
        }
        tracing::warn!(
            "No Yahoo-quotable ticker for ISIN {normalized} (OpenFIGI: {}), will use ISIN as-is",
            figi.as_ref()
                .map_or("no result".to_owned(), |f| f.ticker.clone())
        );
        let fallback = TickerResult {
            ticker: normalized.to_owned(),
            name: None,
        };
        if failed {
            Lookup::Failed(fallback)
        } else {
            Lookup::Answered(fallback)
        }
    }

    fn cached(&self, isin: &str) -> Option<TickerResult> {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(isin)
            .cloned()
    }

    fn remember(&self, isin: &str, result: &TickerResult) {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(isin.to_owned(), result.clone());
    }

    /// OpenFIGI's pick if Yahoo quotes it, else the first of Yahoo's own matches that quotes.
    async fn priceable(&self, isin: &str, figi: Option<TickerResult>) -> Option<TickerResult> {
        let deadline = Instant::now() + VERIFY_BUDGET;
        if let Some(f) = &figi
            && self.yahoo.has_quote(&f.ticker).await
        {
            return figi;
        }
        let mut probed = 0;
        for candidate in self.yahoo.search_symbols(isin).await {
            if figi.as_ref().is_some_and(|f| f.ticker == candidate.symbol) {
                continue;
            }
            if probed == MAX_VERIFIED_CANDIDATES || Instant::now() > deadline {
                break;
            }
            probed += 1;
            if self.yahoo.has_quote(&candidate.symbol).await {
                let name = figi
                    .as_ref()
                    .and_then(|f| f.name.clone())
                    .or(candidate.name);
                return Some(TickerResult {
                    ticker: candidate.symbol,
                    name,
                });
            }
        }
        figi
    }

    /// OpenFIGI's listing for `isin`: `Ok(None)` when it answered without one, `Err` when the
    /// call failed (transport error, timeout, non-2xx status, unreadable body).
    async fn fetch(&self, isin: &str) -> Result<Option<TickerResult>, LookupFailed> {
        let what = format!("ISIN {isin}");
        let Some(answer) = self.post_mapping(&[isin], &what).await?.into_iter().next() else {
            return Ok(None);
        };
        let answer = answer.ok_or(LookupFailed)?;
        if let Some(error) = &answer.error {
            tracing::warn!("OpenFIGI error for ISIN {isin}: {}", safe(error));
            return Ok(None);
        }
        listing(isin, answer)
    }

    /// The listing of each of `isins` (OpenFIGI answers job by job, in order), without the
    /// jobs it reports an error on or answers in another shape. `Err` when the call failed, does
    /// not answer every job or has no job this code can read.
    async fn fetch_batch(
        &self,
        isins: &[String],
    ) -> Result<Vec<(String, Option<TickerResult>)>, LookupFailed> {
        let jobs: Vec<&str> = isins.iter().map(String::as_str).collect();
        let what = format!("{} ISINs", isins.len());
        let answers = self.post_mapping(&jobs, &what).await?;
        if answers.len() != isins.len() {
            tracing::warn!("OpenFIGI API answer incomplete for {what}");
            return Err(LookupFailed);
        }
        let mut listings = Vec::with_capacity(isins.len());
        let mut unreadable = 0_usize;
        for (isin, answer) in isins.iter().zip(answers) {
            match answer {
                Some(answer) if answer.error.is_some() => {}
                Some(answer) => match listing(isin, answer) {
                    Ok(found) => listings.push((isin.clone(), found)),
                    Err(LookupFailed) => unreadable += 1,
                },
                None => unreadable += 1,
            }
        }
        if unreadable == isins.len() {
            return Err(LookupFailed);
        }
        Ok(listings)
    }

    /// OpenFIGI's answer to each job, None in the place of an unreadable one.
    async fn post_mapping(
        &self,
        isins: &[&str],
        what: &str,
    ) -> Result<Vec<Option<Job>>, LookupFailed> {
        let jobs: Vec<Value> = isins
            .iter()
            .map(|isin| json!({"idType": "ID_ISIN", "idValue": isin}))
            .collect();
        let response = self
            .http
            .post(format!("{}/v3/mapping", self.base_url))
            .header("Accept", "application/json")
            .json(&jobs)
            .timeout(TIMEOUT)
            .send()
            .await;
        let read = match response {
            Ok(response) => answer::read(PROVIDER, response, MAX_RESPONSE_BYTES).await,
            Err(e) => Err(AnswerError::Network(transport_message(&e))),
        };
        let jobs = read.and_then(|jobs| answer::rows_in_place(PROVIDER, "jobs", jobs));
        jobs.map_err(|e| {
            tracing::warn!("OpenFIGI API request failed for {what}: {e}");
            LookupFailed
        })
    }
}

/// One job's answer: listings, a warning (no identifier found) or an error.
#[derive(Deserialize)]
struct Job {
    data: Option<Vec<Row<Listing>>>,
    warning: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    #[serde(deserialize_with = "nullable")]
    ticker: Option<String>,
    #[serde(deserialize_with = "nullable")]
    exch_code: Option<String>,
    name: Option<String>,
}

/// The listing to quote among one job's answer.
fn listing(isin: &str, answer: Job) -> Result<Option<TickerResult>, LookupFailed> {
    match answer.data {
        Some(data) => answer::rows(PROVIDER, "[].data", data)
            .map(|data| pick_best(isin, &data))
            .map_err(|_| LookupFailed),
        None if answer.warning.is_some() => Ok(None),
        None => {
            answer::unexpected(PROVIDER, "[]: missing field `data`");
            Err(LookupFailed)
        }
    }
}

/// An OpenFIGI call that did not get an answer.
struct LookupFailed;

/// A lookup's outcome: `Failed` carries the ISIN-as-ticker fallback of an unanswered call.
enum Lookup {
    Answered(TickerResult),
    Failed(TickerResult),
}

/// The trimmed, upper-cased ISIN, `None` when blank.
fn normalize(isin: &str) -> Option<String> {
    let trimmed = isin.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_uppercase())
}

/// A blank ISIN resolves to itself, untouched.
fn blank(isin: &str) -> TickerResult {
    TickerResult {
        ticker: isin.to_owned(),
        name: None,
    }
}

fn symbol_of(entry: &Listing) -> Option<String> {
    let normalized = entry.ticker.as_deref()?.trim().to_uppercase();
    SYMBOL.is_match(&normalized).then_some(normalized)
}

/// The listing to quote: the home exchange, else a US one, else a preferred European one, else
/// the first mapped exchange, else any ticker.
fn pick_best(isin: &str, entries: &[Listing]) -> Option<TickerResult> {
    let mut by_exchange: Vec<(&str, TickerResult)> = Vec::new();
    for entry in entries {
        let (Some(ticker), Some(exchange)) = (symbol_of(entry), entry.exch_code.as_deref()) else {
            continue;
        };
        let name = entry.name.clone();
        if let Some((code, suffix)) = EXCHANGE_SUFFIX.iter().find(|(c, _)| *c == exchange)
            && !by_exchange.iter().any(|(c, _)| c == code)
        {
            by_exchange.push((
                code,
                TickerResult {
                    ticker: format!("{ticker}{suffix}"),
                    name,
                },
            ));
        }
    }
    let find = |code: &str| {
        by_exchange
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, r)| r.clone())
    };
    let country: String = isin.chars().take(2).collect::<String>().to_uppercase();
    if let Some((_, home)) = HOME_EXCHANGE.iter().find(|(c, _)| *c == country)
        && let Some(found) = find(home)
    {
        return Some(found);
    }
    if country != "US"
        && let Some(found) = ["US", "NY", "NQ", "OQ", "PQ"].into_iter().find_map(find)
    {
        return Some(found);
    }
    if let Some(found) = EU_PREFERRED.into_iter().find_map(find) {
        return Some(found);
    }
    if let Some((_, first)) = by_exchange.first() {
        return Some(first.clone());
    }
    entries.iter().find_map(|entry| {
        symbol_of(entry).map(|ticker| TickerResult {
            ticker,
            name: entry.name.clone(),
        })
    })
}
