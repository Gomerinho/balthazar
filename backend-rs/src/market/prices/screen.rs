//! The price reader of the screens: what is already known answers at once and the providers are
//! asked behind the answer, one background fetch per key. Only for reads: a write path reads
//! through `PriceService`, which waits for the live price it is about to store.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Days, NaiveDate, Utc};
use futures::stream::{self, StreamExt};
use rust_decimal::Decimal;
use tokio::task::JoinSet;

use super::{ISIN_LOOKUPS_IN_FLIGHT, PriceService};
use crate::ledger::prices::{self, MAX_FALLBACK_AGE_DAYS, PriceRead, Quote};
use crate::ledger::sync_values::java_is_blank;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Ticker,
    Isin,
    Currency,
}

/// The background fetches in progress. A key is in `pending` while a task fetches it, so a
/// provider that hangs holds one task per key however many times a screen is reloaded.
#[derive(Default)]
pub(super) struct Refreshes {
    pending: HashSet<(Kind, String)>,
    tasks: JoinSet<()>,
    started: u64,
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
            .unwrap_or_else(|e| e.into_inner());
        for key in std::mem::take(&mut self.keys) {
            refreshes.pending.remove(&(self.kind, key));
        }
    }
}

impl PriceService {
    fn refresh_behind(self: &Arc<Self>, kind: Kind, mut keys: BTreeSet<String>) {
        let mut refreshes = self.refreshes.lock().unwrap_or_else(|e| e.into_inner());
        if refreshes.stopped {
            return;
        }
        while refreshes.tasks.try_join_next().is_some() {}
        keys.retain(|key| refreshes.pending.insert((kind, key.clone())));
        if keys.is_empty() {
            return;
        }
        refreshes.started += 1;
        let pending = Pending {
            service: Arc::clone(self),
            kind,
            keys,
        };
        refreshes.tasks.spawn(async move {
            let service = &pending.service;
            match pending.kind {
                Kind::Ticker => {
                    service.fetch_live_coalesced(&pending.keys, true).await;
                }
                Kind::Isin => {
                    stream::iter(pending.keys.iter())
                        .for_each_concurrent(ISIN_LOOKUPS_IN_FLIGHT, |isin| async move {
                            service.isin.quote(isin).await;
                        })
                        .await;
                }
                Kind::Currency => {
                    for currency in &pending.keys {
                        service.yahoo.fx_rate_to_eur(Some(currency)).await;
                    }
                }
            }
        });
    }

    /// How many background fetches were started, and whether one is still running.
    pub fn refresh_progress(&self) -> (u64, bool) {
        let refreshes = self.refreshes.lock().unwrap_or_else(|e| e.into_inner());
        (refreshes.started, !refreshes.pending.is_empty())
    }

    /// Aborts the background fetches and starts no more: for the shutdown, before the database
    /// closes.
    pub async fn stop_refreshes(&self) {
        let mut tasks = {
            let mut refreshes = self.refreshes.lock().unwrap_or_else(|e| e.into_inner());
            refreshes.stopped = true;
            std::mem::take(&mut refreshes.tasks)
        };
        tasks.shutdown().await;
    }
}

/// `PriceRead` for the screens. A fresh price is live; otherwise the last one known (this
/// process's or price_snapshot's, within the usual fallback window) answers at once as not live,
/// and is fetched again behind the answer. Only what has nothing known is waited for.
pub struct ScreenPrices(pub(in crate::market) Arc<PriceService>);

impl ScreenPrices {
    /// The day something fetched at `at` counts for, None past the fallback window.
    fn within_window(&self, at: DateTime<Utc>, today: NaiveDate) -> Option<NaiveDate> {
        let day = at.with_timezone(&self.0.clock.zone()).date_naive();
        (day + Days::new(MAX_FALLBACK_AGE_DAYS) >= today).then_some(day)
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
        let service = &self.0;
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
            .unwrap_or_else(|e| {
                tracing::warn!("Could not read the recorded prices: {e}");
                HashMap::new()
            });
        let mut refresh = BTreeSet::new();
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
                    if due {
                        refresh.insert(ticker.clone());
                    }
                    resolved.insert(ticker, quote);
                }
                None => {
                    unknown.insert(ticker);
                }
            }
        }
        if !refresh.is_empty() {
            service.refresh_behind(Kind::Ticker, refresh);
        }
        if !unknown.is_empty() {
            resolved.extend(service.quotes(&unknown, crypto_only, today).await);
        }
        resolved
    }

    async fn isin_quotes(
        &self,
        isins: &BTreeSet<String>,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        let service = &self.0;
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
        let mut refresh = BTreeSet::new();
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
                    if due {
                        refresh.insert(isin.clone());
                    }
                    resolved.insert(isin, quote);
                }
                None => {
                    unknown.insert(isin);
                }
            }
        }
        if !refresh.is_empty() {
            service.refresh_behind(Kind::Isin, refresh);
        }
        if !unknown.is_empty() {
            resolved.extend(service.isin_quotes(&unknown, today).await);
        }
        resolved
    }

    /// No rate is recorded anywhere, so the only earlier one is the one this process was given;
    /// without it the rate is waited for, as an amount would otherwise stand unconverted.
    async fn fx_rate_eur(&self, currency: &str) -> Option<Decimal> {
        let service = &self.0;
        let known = service.yahoo.known_fx_rate_to_eur(currency);
        if let Some(Some(rate)) = known.fresh {
            return Some(rate);
        }
        let today = service.clock.today();
        match known.last_hit {
            Some((rate, at)) if self.within_window(at, today).is_some() => {
                if known.fresh.is_none() {
                    service.refresh_behind(Kind::Currency, BTreeSet::from([currency.to_owned()]));
                }
                Some(rate)
            }
            _ => service.fx_rate_eur(currency).await,
        }
    }
}
