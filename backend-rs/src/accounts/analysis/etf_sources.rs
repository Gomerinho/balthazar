//! The two ETF look-through sources, each the market client's answer in the analysis' terms.

use std::sync::Arc;

use async_trait::async_trait;

use super::seams::EtfCompositionProvider;
use crate::accounts::security::{
    AmbiguousSectorCollision, EtfComposition, FundFacts, SecurityRef, WeightedSlice,
};
use crate::market::Market;
use crate::market::answer::AnswerError;
use crate::market::boursorama::Boursorama;
use crate::market::justetf::{
    self, DistributionPolicy, JustEtf, Replication, proxy_isin_for_index,
};

/// The sources in the order the analysis asks them. Boursorama stays ahead of justETF:
/// up to 10 slices per axis with no large residual, while justETF supplies fund facts
/// (TER/distribution/replication) and synthetic-ETF index-proxy fallback.
///
/// Observed on 2026-06-01: the iShares product screener answers 500 and its holdings CSV 404.
/// Observed on 2026-08-15: Yahoo's `quoteSummary` answers 401 `Invalid Crumb`, and its `getcrumb`
/// answers `Too Many Requests`.
pub fn providers(market: &Market) -> Vec<Arc<dyn EtfCompositionProvider>> {
    vec![
        Arc::new(BoursoramaComposition(market.boursorama().clone())),
        Arc::new(JustEtfComposition {
            justetf: market.justetf().clone(),
            boursorama: market.boursorama().clone(),
        }),
    ]
}

fn map_etf_slices(items: Vec<justetf::WeightedSlice>) -> Vec<WeightedSlice> {
    items
        .into_iter()
        .map(|s| WeightedSlice {
            label: s.label,
            percent: s.percent,
        })
        .collect()
}

fn map_ambiguous_sectors(
    items: Vec<justetf::AmbiguousSectorCollision>,
) -> Vec<AmbiguousSectorCollision> {
    items
        .into_iter()
        .map(|c| AmbiguousSectorCollision {
            raw_label: c.raw_label,
            sector_a: c.sector_a,
            sector_b: c.sector_b,
            weights: c.weights,
        })
        .collect()
}

struct BoursoramaComposition(Arc<Boursorama>);

#[async_trait]
impl EtfCompositionProvider for BoursoramaComposition {
    fn name(&self) -> &'static str {
        "Boursorama"
    }

    fn supports(&self, security: &SecurityRef) -> bool {
        security
            .isin
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || !security.ticker.trim().is_empty()
    }

    async fn fetch(&self, security: &SecurityRef) -> Result<Option<EtfComposition>, AnswerError> {
        let identifier = security
            .isin
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(security.ticker.as_str());
        let Some(comp) = self.0.fetch_composition(identifier).await? else {
            return Ok(None);
        };
        Ok(Some(EtfComposition {
            companies: map_etf_slices(comp.companies),
            countries: map_etf_slices(comp.countries),
            sectors: map_etf_slices(comp.sectors),
            source: Some(comp.source),
            as_of: comp.as_of,
            facts: None,
            index_proxy_isin: None,
            countries_other: comp.countries_other,
            sectors_other: comp.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(comp.ambiguous_sectors),
            dropped_substitution_basket: false,
        }))
    }
}

struct JustEtfComposition {
    justetf: Arc<JustEtf>,
    boursorama: Arc<Boursorama>,
}

impl JustEtfComposition {
    async fn fetch_proxy_raw(
        &self,
        proxy_isin: &str,
    ) -> Result<Option<justetf::EtfComposition>, AnswerError> {
        match self.boursorama.fetch_composition(proxy_isin).await {
            Ok(Some(p)) => Ok(Some(p)),
            Ok(None) => self.justetf.fetch(proxy_isin).await,
            Err(bourso_err) => match self.justetf.fetch(proxy_isin).await {
                Ok(Some(p)) => Ok(Some(p)),
                Ok(None) => Err(bourso_err),
                Err(justetf_err) => Err(justetf_err),
            },
        }
    }
}

#[async_trait]
impl EtfCompositionProvider for JustEtfComposition {
    fn name(&self) -> &'static str {
        "justETF"
    }

    fn supports(&self, security: &SecurityRef) -> bool {
        JustEtf::supports(security.isin.as_deref())
    }

    async fn fetch(&self, security: &SecurityRef) -> Result<Option<EtfComposition>, AnswerError> {
        let Some(isin) = security.isin.as_deref() else {
            return Ok(None);
        };
        let Some(mut comp) = self.justetf.fetch(isin).await? else {
            return Ok(None);
        };
        let candidate_proxy =
            proxy_isin_for_index(comp.index_name.as_deref(), comp.investment_focus.as_deref());
        let mut used_proxy = false;
        if comp.countries.is_empty()
            && comp.sectors.is_empty()
            && let Some(proxy_isin) = candidate_proxy
            && !proxy_isin.eq_ignore_ascii_case(isin)
            && let Some(p) = self.fetch_proxy_raw(proxy_isin).await?
            && (!p.countries.is_empty() || !p.sectors.is_empty() || !p.ambiguous_sectors.is_empty())
        {
            comp.countries = p.countries;
            comp.sectors = p.sectors;
            comp.countries_other = p.countries_other;
            comp.sectors_other = p.sectors_other;
            comp.ambiguous_sectors = p.ambiguous_sectors;
            if comp.companies.is_empty() {
                comp.companies = p.companies;
            }
            comp.source = format!("{} (proxy)", p.source);
            if comp.as_of.is_none() {
                comp.as_of = p.as_of;
            }
            used_proxy = true;
        }
        let facts = comp.facts.map(|f| FundFacts {
            ter_percent: f.ter_percent,
            distribution_policy: f.distribution_policy.map(|p| {
                match p {
                    DistributionPolicy::Accumulating => "ACCUMULATING",
                    DistributionPolicy::Distributing => "DISTRIBUTING",
                }
                .to_owned()
            }),
            replication: f.replication.map(|r| {
                match r {
                    Replication::Physical => "PHYSICAL",
                    Replication::Synthetic => "SYNTHETIC",
                }
                .to_owned()
            }),
            domicile_country_key: f.domicile_country_key,
            source: Some(f.source),
        });
        Ok(Some(EtfComposition {
            companies: map_etf_slices(comp.companies),
            countries: map_etf_slices(comp.countries),
            sectors: map_etf_slices(comp.sectors),
            source: Some(comp.source),
            as_of: comp.as_of,
            facts,
            index_proxy_isin: (!used_proxy)
                .then_some(candidate_proxy)
                .flatten()
                .map(str::to_owned),
            countries_other: comp.countries_other,
            sectors_other: comp.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(comp.ambiguous_sectors),
            dropped_substitution_basket: false,
        }))
    }

    async fn fetch_index_proxy(
        &self,
        proxy_isin: &str,
    ) -> Result<Option<EtfComposition>, AnswerError> {
        let Some(proxy) = self.fetch_proxy_raw(proxy_isin).await? else {
            return Ok(None);
        };
        if proxy.countries.is_empty()
            && proxy.sectors.is_empty()
            && proxy.ambiguous_sectors.is_empty()
        {
            return Ok(None);
        }
        Ok(Some(EtfComposition {
            companies: map_etf_slices(proxy.companies),
            countries: map_etf_slices(proxy.countries),
            sectors: map_etf_slices(proxy.sectors),
            source: Some(format!("{} (proxy)", proxy.source)),
            as_of: proxy.as_of,
            facts: None,
            index_proxy_isin: None,
            countries_other: proxy.countries_other,
            sectors_other: proxy.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(proxy.ambiguous_sectors),
            dropped_substitution_basket: false,
        }))
    }
}
