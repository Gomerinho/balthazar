//! The price reader of the screens: what is already known answers at once and the providers are
//! asked behind the answer, one background fetch per key. Only inside a screen's request (see
//! [`in_screen_request`]): elsewhere, MCP tools included, it waits like `PriceService`, as nothing
//! there can say a figure is old.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use tracing::Instrument;

use async_trait::async_trait;
use chrono::{DateTime, Days, NaiveDate, Utc};
use futures::stream::{self, StreamExt};
use rust_decimal::Decimal;
use tokio::task::JoinSet;

use super::{ISIN_LOOKUPS_IN_FLIGHT, PriceService, eur_only_quotes};
use crate::http::{Answer, in_screen_request, mark_answer};
use crate::ledger::prices::{self, MAX_FALLBACK_AGE_DAYS, PriceRead, Quote};
use crate::ledger::sync_values::java_is_blank;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Ticker,
    Isin,
}

/// The background fetches in progress. A key is in `pending` while a task fetches it, so a
/// provider that hangs holds one task per key however many times a screen is reloaded.
#[derive(Default)]
pub(super) struct Refreshes {
    pending: HashSet<(Kind, String)>,
    tasks: JoinSet<()>,
    /// How many background fetches ended with at least one value.
    landed: u64,
    stopped: bool,
}

/// Frees the keys of a background fetch when it ends, finished or aborted.
struct Pending {
    service: Arc<PriceService>,
    kind: Kind,
    keys: BTreeSet<String>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        let mut refreshes = self
            .service
            .refreshes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for key in std::mem::take(&mut self.keys) {
            refreshes.pending.remove(&(self.kind, key));
        }
    }
}

impl PriceService {
    /// Takes the keys answered with an earlier value, each with whether it is due a fetch (a
    /// recent miss is not). Fetches the due ones nobody is fetching, and marks the request if any
    /// of them is being fetched.
    fn refresh_behind(self: &Arc<Self>, kind: Kind, behind: BTreeMap<String, bool>) {
        let mut refreshes = self
            .refreshes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if refreshes.stopped {
            return;
        }
        while refreshes.tasks.try_join_next().is_some() {}
        let mut keys = BTreeSet::new();
        let mut awaited = false;
        for (key, due) in behind {
            let entry = (kind, key);
            if refreshes.pending.contains(&entry) {
                awaited = true;
            } else if due {
                awaited = true;
                keys.insert(entry.1.clone());
                refreshes.pending.insert(entry);
            }
        }
        if awaited {
            mark_answer(Answer::Refreshing);
        }
        if keys.is_empty() {
            return;
        }
        let pending = Pending {
            service: Arc::clone(self),
            kind,
            keys,
        };
        refreshes.tasks.spawn(
            async move {
                let service = &pending.service;
                let landed = match pending.kind {
                    Kind::Ticker => !service
                        .fetch_live_coalesced(&pending.keys, true)
                        .await
                        .is_empty(),
                    Kind::Isin => stream::iter(pending.keys.iter().cloned())
                        .map(|isin| async move { service.isin.quote(&isin).await })
                        .buffer_unordered(ISIN_LOOKUPS_IN_FLIGHT)
                        .collect::<Vec<_>>()
                        .await
                        .iter()
                        .any(Option::is_some),
                };
                // Counted while the keys are still pending: nobody sees them over but not counted.
                if landed {
                    let mut refreshes = service
                        .refreshes
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    refreshes.landed += 1;
                }
            }
            .in_current_span(),
        );
    }

    /// Whether a background fetch is running, and how many have brought a value so far.
    pub fn refresh_progress(&self) -> (bool, u64) {
        let refreshes = self
            .refreshes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (!refreshes.pending.is_empty(), refreshes.landed)
    }

    /// Aborts the background fetches and starts no more: for the shutdown, before the database
    /// closes.
    pub async fn stop_refreshes(&self) {
        let mut tasks = {
            let mut refreshes = self
                .refreshes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            refreshes.stopped = true;
            std::mem::take(&mut refreshes.tasks)
        };
        tasks.shutdown().await;
    }
}

/// `PriceRead` for the screens. In a screen's request a fresh price is live; otherwise the last
/// one known (this process's or price_snapshot's, within the usual fallback window) answers at
/// once as not live, and is fetched again behind the answer. Only what has nothing known is waited
/// for.
pub struct ScreenPrices(pub(in crate::market) Arc<PriceService>);

impl ScreenPrices {
    /// The day something fetched at `at` counts for, None past the fallback window.
    fn within_window(&self, at: DateTime<Utc>, today: NaiveDate) -> Option<NaiveDate> {
        let day = at.with_timezone(&self.0.clock.zone()).date_naive();
        (day + Days::new(MAX_FALLBACK_AGE_DAYS) >= today).then_some(day)
    }

    /// The screen says so under its total, whether or not a fetch is about to replace the price.
    fn note_earlier(quotes: &HashMap<String, Quote>) {
        if quotes.values().any(|quote| !quote.live) {
            mark_answer(Answer::Earlier);
        }
    }

    /// The newer of what memory and price_snapshot hold, memory on the same day.
    fn newest(memory: Option<Quote>, recorded: Option<Quote>) -> Option<Quote> {
        match (memory, recorded) {
            (Some(m), Some(r)) => Some(if r.as_of > m.as_of { r } else { m }),
            (m, r) => m.or(r),
        }
    }
}

#[async_trait]
impl PriceRead for ScreenPrices {
    async fn quotes(
        &self,
        tickers: &BTreeSet<String>,
        crypto_only: bool,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        if crate::http::dev_fault::price_unavailable() {
            return eur_only_quotes(tickers, today);
        }
        let service = &self.0;
        if !in_screen_request() {
            return service.quotes(tickers, crypto_only, today).await;
        }
        let live = |price| Quote {
            price,
            as_of: today,
            live: true,
        };
        let mut candidates: BTreeSet<String> = tickers
            .iter()
            .filter(|t| !java_is_blank(t))
            .map(|t| t.to_uppercase())
            .collect();
        let mut resolved = HashMap::new();
        if candidates.remove("EUR") {
            resolved.insert("EUR".to_owned(), live(Decimal::ONE));
        }
        if crypto_only && !candidates.is_empty() {
            candidates = service.crypto_of(&candidates).await;
        }
        // Whether each ticker without a fresh price is due a fetch (a recent miss is not).
        let mut behind = HashMap::new();
        for ticker in candidates {
            match service.cached(&ticker) {
                Some(Some(price)) => {
                    resolved.insert(ticker, live(price));
                }
                miss => {
                    behind.insert(ticker, miss.is_none());
                }
            }
        }
        if behind.is_empty() {
            return resolved;
        }
        let keys: BTreeSet<String> = behind.keys().cloned().collect();
        let mut recorded = prices::last_known_prices(&service.db, &keys, today)
            .await
            // allowed(swallowed-db-error): logged, and the tickers are then asked for live instead
            .unwrap_or_else(|e| {
                tracing::warn!("Could not read the recorded prices: {e}");
                HashMap::new()
            });
        let mut outdated = BTreeMap::new();
        let mut unknown = BTreeSet::new();
        for (ticker, due) in behind {
            let memory = service.last_hit(&ticker).and_then(|(price, at)| {
                Some(Quote {
                    price,
                    as_of: self.within_window(at, today)?,
                    live: false,
                })
            });
            let recorded = recorded.remove(&ticker).map(|s| Quote {
                price: s.price_eur,
                as_of: s.date,
                live: false,
            });
            match Self::newest(memory, recorded) {
                Some(quote) => {
                    outdated.insert(ticker.clone(), due);
                    resolved.insert(ticker, quote);
                }
                None => {
                    unknown.insert(ticker);
                }
            }
        }
        service.refresh_behind(Kind::Ticker, outdated);
        if !unknown.is_empty() {
            resolved.extend(service.quotes(&unknown, crypto_only, today).await);
        }
        Self::note_earlier(&resolved);
        resolved
    }

    async fn isin_quotes(
        &self,
        isins: &BTreeSet<String>,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        if crate::http::dev_fault::price_unavailable() {
            return HashMap::new();
        }
        let service = &self.0;
        if !in_screen_request() {
            return service.isin_quotes(isins, today).await;
        }
        let mut resolved = HashMap::new();
        let mut behind = HashMap::new();
        for isin in isins {
            match service.isin.fresh(isin) {
                Some(Some(quote)) => {
                    resolved.insert(
                        isin.clone(),
                        Quote {
                            price: quote.price_eur,
                            as_of: quote.as_of.unwrap_or(today),
                            live: true,
                        },
                    );
                }
                miss => {
                    behind.insert(isin.clone(), miss.is_none());
                }
            }
        }
        if behind.is_empty() {
            return resolved;
        }
        let keys: BTreeSet<String> = behind.keys().cloned().collect();
        let mut recorded = prices::recorded_isin_quotes(&service.db, &keys, today).await;
        let mut outdated = BTreeMap::new();
        let mut unknown = BTreeSet::new();
        for (isin, due) in behind {
            let memory = service.isin.last_hit(&isin).and_then(|(quote, at)| {
                let fetched = self.within_window(at, today)?;
                let as_of = quote.as_of.unwrap_or(fetched);
                (as_of + Days::new(MAX_FALLBACK_AGE_DAYS) >= today).then_some(Quote {
                    price: quote.price_eur,
                    as_of,
                    live: false,
                })
            });
            match Self::newest(memory, recorded.remove(&isin)) {
                Some(quote) => {
                    outdated.insert(isin.clone(), due);
                    resolved.insert(isin, quote);
                }
                None => {
                    unknown.insert(isin);
                }
            }
        }
        service.refresh_behind(Kind::Isin, outdated);
        if !unknown.is_empty() {
            resolved.extend(service.isin_quotes(&unknown, today).await);
        }
        Self::note_earlier(&resolved);
        resolved
    }

    /// Waited for as everywhere else: an amount converted at an earlier rate would say nothing
    /// of it.
    async fn fx_rate_eur(&self, currency: &str) -> Option<Decimal> {
        self.0.fx_rate_eur(currency).await
    }
}
