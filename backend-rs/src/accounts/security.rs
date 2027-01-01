//! SecurityController and SecurityInsightService: a security's asset type and, for a fund, its
//! composition. Reference data, not member-scoped.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::extract::{Query, State};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::accounts::analysis::seams::AnalysisSeams;
use crate::auth::Auth;
use crate::db::{self, DbExec};
use crate::error::AppResult;
use crate::http::json::Path;
use crate::http::routes::Routes;
use crate::ledger::sync_values::java_is_blank;
use crate::market::answer::AnswerError;
use crate::market::yahoo::YahooFinance;

pub fn register(routes: &mut Routes) {
    routes.get("/api/securities/{ticker}/insight", insight);
}

/// How a security is identified when asking a provider (SecurityRef).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityRef {
    pub ticker: String,
    pub name: Option<String>,
    pub isin: Option<String>,
}

/// WeightedSlice: a company, country or sector and its weight in percent.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightedSlice {
    pub label: String,
    #[serde(with = "crate::accounts::jdecimal")]
    pub percent: Decimal,
}

/// FundFacts: what a fund costs and how it behaves.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FundFacts {
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub ter_percent: Option<Decimal>,
    pub distribution_policy: Option<String>,
    pub replication: Option<String>,
    pub domicile_country_key: Option<String>,
    pub source: Option<String>,
}

impl FundFacts {
    fn is_empty(&self) -> bool {
        self.ter_percent.is_none()
            && self.distribution_policy.is_none()
            && self.replication.is_none()
            && self.domicile_country_key.is_none()
    }
}

/// Two Boursorama occurrences sharing a French label known to collide between two canonical sectors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousSectorCollision {
    pub raw_label: String,
    pub sector_a: String,
    pub sector_b: String,
    pub weights: [Decimal; 2],
}

/// EtfComposition.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EtfComposition {
    pub companies: Vec<WeightedSlice>,
    pub countries: Vec<WeightedSlice>,
    pub sectors: Vec<WeightedSlice>,
    pub source: Option<String>,
    pub as_of: Option<NaiveDate>,
    pub facts: Option<FundFacts>,
    /// Internal hint from a metadata provider (justETF): physical reference ETF ISIN for the
    /// tracked index, used if a synthetic ETF's primary breakdown came from its substitution
    /// basket rather than the index. Never serialized.
    #[serde(skip)]
    pub index_proxy_isin: Option<String>,
    /// Explicit "Other" / "Autres" weight removed while parsing countries, persisted as `"other"`
    /// in `security_composition_slice` so `spread()` never erases it by normalizing to 100 %.
    #[serde(skip)]
    pub countries_other: Option<Decimal>,
    /// Explicit "Other" / "Autres" weight removed while parsing sectors.
    #[serde(skip)]
    pub sectors_other: Option<Decimal>,
    /// Known duplicate-raw-label sector collisions awaiting disambiguation in `resolve_composition`.
    #[serde(skip)]
    pub ambiguous_sectors: Vec<AmbiguousSectorCollision>,
    /// True when a synthetic ETF's suspected substitution basket was dropped with no replacement,
    /// telling profile refresh to clear any stale collateral slices already in the database.
    #[serde(skip)]
    pub dropped_substitution_basket: bool,
}

impl EtfComposition {
    fn has_any_data(&self) -> bool {
        !self.companies.is_empty()
            || !self.countries.is_empty()
            || !self.sectors.is_empty()
            || !self.ambiguous_sectors.is_empty()
    }
}

db::string_enum!(AssetType {
    Etf = "ETF",
    Stock = "STOCK",
    Crypto = "CRYPTO",
    Unknown = "UNKNOWN",
});

/// SecurityInsightResponse.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityInsightResponse {
    pub ticker: Option<String>,
    pub asset_type: AssetType,
    pub composition: Option<EtfComposition>,
    /// The instrument whose price the line follows (#1034), when this insight is that
    /// instrument's because the line's own says nothing. Never cached.
    pub followed: Option<String>,
    /// The sector key the ISIN's listing carried when it gave `asset_type`. The profile refresh
    /// reads it here instead of asking the quote source again. Not part of the API.
    #[serde(skip)]
    pub listing_sector: Option<String>,
    /// First provider error encountered while fetching ETF composition. Recorded on
    /// `security_profile.last_error` by profile refresh; not part of the API.
    #[serde(skip)]
    pub composition_error: Option<String>,
}

const CACHE_TTL_DAYS: i64 = 3;
const MAX_CACHE_ENTRIES: usize = 1024;

type Cached = (SecurityInsightResponse, DateTime<Utc>);

/// SecurityInsightService's in-memory cache, one per process (state.accounts.analysis).
#[derive(Default)]
pub struct InsightCache(Mutex<HashMap<String, Cached>>);

/// getInsight, cached for three days per ticker (and ISIN when one is given).
pub async fn get_insight<'e>(
    db: impl DbExec<'e>,
    seams: &AnalysisSeams,
    yahoo: &YahooFinance,
    ticker: &str,
    name: Option<&str>,
    isin: Option<&str>,
    now: DateTime<Utc>,
) -> db::Result<SecurityInsightResponse> {
    if java_is_blank(ticker) {
        return Ok(SecurityInsightResponse {
            ticker: Some(ticker.to_owned()),
            asset_type: AssetType::Unknown,
            composition: None,
            followed: None,
            listing_sector: None,
            composition_error: None,
        });
    }
    let upper = ticker.to_uppercase();
    let key = match isin.filter(|i| !java_is_blank(i)) {
        Some(isin) => format!("{upper}|{isin}"),
        None => upper.clone(),
    };
    if let Some(cached) = cache_get(&seams.insights, &key, now) {
        return Ok(cached);
    }
    let mut asset_type = classify(db, yahoo, &upper).await?;
    let isin_ref = isin.filter(|i| !java_is_blank(i));
    let raw_isin = isin_ref
        .map(str::to_owned)
        .or_else(|| crate::ledger::instrument::is_isin(&upper).then(|| upper.clone()));
    let listing_isin = raw_isin
        .as_deref()
        .and_then(crate::ledger::instrument::normalize_isin);
    let (composition, composition_error) = if asset_type == AssetType::Etf
        || (asset_type == AssetType::Unknown && raw_isin.is_some())
    {
        let (comp, err) = resolve_composition(
            seams,
            &SecurityRef {
                ticker: ticker.to_owned(),
                name: name.map(str::to_owned),
                isin: raw_isin,
            },
        )
        .await;
        if comp.is_some() && asset_type == AssetType::Unknown {
            asset_type = AssetType::Etf;
        }
        (comp, err)
    } else {
        (None, None)
    };
    // A line held under its ISIN, or whose ticker the quote source does not chart, has no symbol
    // to ask the type of. Still unknown here means no fund published a composition for it
    // either: what the quote source indexes under the ISIN says what it is, a share most of the
    // time. Only a valid ISIN is searched, so a 12-character symbol is never taken for one.
    let mut listing_sector = None;
    if asset_type == AssetType::Unknown
        && let Some(listing_isin) = listing_isin.as_deref()
        && let Some((instrument_type, sector)) = yahoo.isin_listing(listing_isin).await
    {
        asset_type = asset_type_of(&instrument_type);
        listing_sector = sector;
    }
    let response = SecurityInsightResponse {
        ticker: Some(upper),
        asset_type,
        composition,
        followed: None,
        listing_sector,
        composition_error,
    };
    // Never cache an UNKNOWN result with no composition while the type provider is rate-limited,
    // nor a response whose composition provider failed; otherwise a transient outage or page-shape
    // error would stay pinned in memory for CACHE_TTL_DAYS.
    let rate_limited_unknown = response.asset_type == AssetType::Unknown
        && response.composition.is_none()
        && yahoo.cooldown().active();
    if !rate_limited_unknown && response.composition_error.is_none() {
        cache_put(&seams.insights, key, response.clone(), now);
    }
    Ok(response)
}

fn cache_get(
    cache: &InsightCache,
    key: &str,
    now: DateTime<Utc>,
) -> Option<SecurityInsightResponse> {
    let mut cache = cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match cache.get(key) {
        Some((response, at)) if now <= *at + Duration::days(CACHE_TTL_DAYS) => {
            Some(response.clone())
        }
        Some(_) => {
            cache.remove(key);
            None
        }
        None => None,
    }
}

fn cache_put(
    cache: &InsightCache,
    key: String,
    response: SecurityInsightResponse,
    now: DateTime<Utc>,
) {
    let mut cache = cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !cache.contains_key(&key) && cache.len() >= MAX_CACHE_ENTRIES {
        let cutoff = now - Duration::days(CACHE_TTL_DAYS);
        cache.retain(|_, (_, at)| *at >= cutoff);
        if cache.len() >= MAX_CACHE_ENTRIES
            && let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest);
        }
    }
    cache.insert(key, (response, now));
}

/// A coin the crypto registry knows, else the instrument type the quote source reports.
async fn classify<'e>(
    db: impl DbExec<'e>,
    yahoo: &YahooFinance,
    upper: &str,
) -> db::Result<AssetType> {
    let coin: bool = db::query_scalar(db::sql!(
        "SELECT EXISTS(SELECT 1 FROM crypto_asset WHERE upper(ticker) = ?1)"
    ))
    .bind(upper)
    .fetch_one(db)
    .await?;
    if coin {
        return Ok(AssetType::Crypto);
    }
    let Some(kind) = yahoo.instrument_type(upper).await else {
        return Ok(AssetType::Unknown);
    };
    Ok(asset_type_of(&kind))
}

/// The asset type for an instrument type as the quote source spells it.
fn asset_type_of(kind: &str) -> AssetType {
    match kind.to_uppercase().as_str() {
        "ETF" | "MUTUALFUND" => AssetType::Etf,
        "EQUITY" => AssetType::Stock,
        "CRYPTOCURRENCY" => AssetType::Crypto,
        _ => AssetType::Unknown,
    }
}

fn format_provider_error(provider: &str, err: &AnswerError) -> String {
    match err {
        AnswerError::Shape(place) => format!("{provider}: unexpected answer at {place}"),
        other => format!("{provider}: {other}"),
    }
}

/// The breakdown whole from the first provider that has one; the facts from whichever has them.
/// When a synthetic ETF's primary breakdown lists physical equity holdings (indicating a swap
/// substitution/collateral basket rather than index exposure), replaces it with the physical
/// index proxy or the secondary provider's index breakdown.
async fn resolve_composition(
    seams: &AnalysisSeams,
    security: &SecurityRef,
) -> (Option<EtfComposition>, Option<String>) {
    let mut slices: Option<EtfComposition> = None;
    let mut slices_provider_idx: Option<usize> = None;
    let mut fallback_slices: Option<EtfComposition> = None;
    let mut facts: Option<FundFacts> = None;
    let mut facts_provider_idx: Option<usize> = None;
    let mut proxy_isin: Option<String> = None;
    let mut sources: Vec<String> = Vec::new();
    let mut first_error: Option<String> = None;
    for (idx, provider) in seams.etf_compositions.iter().enumerate() {
        if !provider.supports(security) {
            continue;
        }
        if slices.is_some() && facts.is_some() {
            break;
        }
        let answer = match provider.fetch(security).await {
            Ok(Some(answer)) => answer,
            Ok(None) => continue,
            Err(err) => {
                first_error.get_or_insert_with(|| format_provider_error(provider.name(), &err));
                continue;
            }
        };
        let answer_facts = answer.facts.clone();
        if proxy_isin.is_none() && answer.index_proxy_isin.is_some() {
            proxy_isin = answer.index_proxy_isin.clone();
        }
        if slices.is_none() && answer.has_any_data() {
            if let Some(source) = &answer.source {
                sources.push(source.clone());
            }
            slices = Some(answer);
            slices_provider_idx = Some(idx);
        } else if fallback_slices.is_none()
            && (!answer.countries.is_empty() || !answer.sectors.is_empty())
        {
            fallback_slices = Some(answer);
        }
        if facts.is_none()
            && let Some(f) = answer_facts.filter(|f| !f.is_empty())
        {
            if let Some(source) = &f.source
                && !sources.contains(source)
            {
                sources.push(source.clone());
            }
            facts = Some(f);
            facts_provider_idx = Some(idx);
        }
    }
    let is_synthetic = facts
        .as_ref()
        .and_then(|f| f.replication.as_deref())
        .is_some_and(|r| r.eq_ignore_ascii_case("SYNTHETIC"));
    let suspected_substitution_basket = is_synthetic
        && slices_provider_idx != facts_provider_idx
        && slices.as_ref().is_some_and(|s| !s.companies.is_empty());
    let mut dropped_substitution_basket = false;
    if suspected_substitution_basket {
        let mut replacement: Option<EtfComposition> = None;
        if let Some(proxy) = proxy_isin.as_deref()
            && !security
                .isin
                .as_deref()
                .is_some_and(|own| own.eq_ignore_ascii_case(proxy))
        {
            for provider in &seams.etf_compositions {
                match provider.fetch_index_proxy(proxy).await {
                    Ok(Some(comp))
                        if !comp.countries.is_empty()
                            || !comp.sectors.is_empty()
                            || !comp.ambiguous_sectors.is_empty() =>
                    {
                        replacement = Some(comp);
                        break;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        first_error
                            .get_or_insert_with(|| format_provider_error(provider.name(), &err));
                    }
                }
            }
        }
        if replacement.is_none() {
            replacement = fallback_slices.take();
        }
        if let Some(rep) = replacement {
            sources.clear();
            if let Some(src) = &rep.source {
                sources.push(src.clone());
            }
            if let Some(f_src) = facts.as_ref().and_then(|f| f.source.as_ref())
                && !sources.contains(f_src)
            {
                sources.push(f_src.clone());
            }
            slices = Some(rep);
        } else {
            tracing::warn!(
                ticker = %security.ticker,
                isin = security.isin.as_deref().unwrap_or(""),
                "Synthetic ETF returned a suspected substitution basket with no index proxy or fallback breakdown; treating composition as unknown"
            );
            slices = None;
            dropped_substitution_basket = true;
            sources.clear();
            if let Some(f_src) = facts.as_ref().and_then(|f| f.source.as_ref()) {
                sources.push(f_src.clone());
            }
        }
    }
    if let Some(ref mut chosen) = slices {
        let reference_sectors = fallback_slices
            .as_ref()
            .map_or_default(|f| f.sectors.as_slice());
        disambiguate_sectors(chosen, reference_sectors);
    }
    if slices.is_none() && facts.is_none() {
        return (None, first_error);
    }
    let source = Some(sources.join(" · "));
    let composition = Some(match slices {
        None => EtfComposition {
            companies: Vec::new(),
            countries: Vec::new(),
            sectors: Vec::new(),
            source,
            as_of: None,
            facts,
            index_proxy_isin: None,
            countries_other: None,
            sectors_other: None,
            ambiguous_sectors: Vec::new(),
            dropped_substitution_basket,
        },
        Some(s) => EtfComposition {
            companies: s.companies,
            countries: s.countries,
            sectors: s.sectors,
            source,
            as_of: s.as_of,
            facts,
            index_proxy_isin: None,
            countries_other: s.countries_other,
            sectors_other: s.sectors_other,
            ambiguous_sectors: Vec::new(),
            dropped_substitution_basket,
        },
    });
    (composition, first_error)
}

/// Resolves known duplicate-raw-label sector collisions (e.g. Boursorama emitting "Biens de
/// consommation cycliques" twice for cyclical + defensive, or "Finance" twice for financials +
/// real estate) against the secondary provider's (justETF top-4) sectors.
///
/// - If the reference breakdown names one (or both) of the twin sectors, assigns the occurrence
///   with the closest weight to that sector and the other occurrence to the twin sector.
/// - Otherwise, sends both ambiguous occurrences to `"other"` rather than guessing a named sector.
fn disambiguate_sectors(chosen: &mut EtfComposition, reference_sectors: &[WeightedSlice]) {
    if chosen.ambiguous_sectors.is_empty() {
        return;
    }
    let source_name = chosen.source.as_deref().unwrap_or("unknown").to_owned();
    let collisions = std::mem::take(&mut chosen.ambiguous_sectors);
    for collision in collisions {
        let [w0, w1] = collision.weights;
        let ref_a = reference_sectors
            .iter()
            .find(|s| s.label == collision.sector_a)
            .map(|s| s.percent);
        let ref_b = reference_sectors
            .iter()
            .find(|s| s.label == collision.sector_b)
            .map(|s| s.percent);
        let assignment = match (ref_a, ref_b) {
            (Some(ja), Some(jb)) => {
                let direct_err = (w0 - ja).abs() + (w1 - jb).abs();
                let swapped_err = (w1 - ja).abs() + (w0 - jb).abs();
                if direct_err <= swapped_err {
                    Some((w0, w1))
                } else {
                    Some((w1, w0))
                }
            }
            (Some(ja), None) => {
                if (w0 - ja).abs() <= (w1 - ja).abs() {
                    Some((w0, w1))
                } else {
                    Some((w1, w0))
                }
            }
            (None, Some(jb)) => {
                if (w0 - jb).abs() <= (w1 - jb).abs() {
                    Some((w1, w0))
                } else {
                    Some((w0, w1))
                }
            }
            (None, None) => None,
        };
        if let Some((for_a, for_b)) = assignment {
            add_or_merge_slice(&mut chosen.sectors, &collision.sector_a, for_a);
            add_or_merge_slice(&mut chosen.sectors, &collision.sector_b, for_b);
        } else {
            tracing::debug!(
                source = source_name.as_str(),
                raw_label = collision.raw_label.as_str(),
                sector_a = collision.sector_a.as_str(),
                sector_b = collision.sector_b.as_str(),
                "Ambiguous duplicate sector label not disambiguated by reference breakdown; routing to other"
            );
            add_or_merge_slice(&mut chosen.sectors, "other", w0 + w1);
        }
    }
}

fn add_or_merge_slice(slices: &mut Vec<WeightedSlice>, label: &str, percent: Decimal) {
    if percent <= Decimal::ZERO {
        return;
    }
    if let Some(existing) = slices.iter_mut().find(|s| s.label == label) {
        existing.percent += percent;
    } else {
        slices.push(WeightedSlice {
            label: label.to_owned(),
            percent,
        });
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightQuery {
    name: Option<String>,
    /// The account of the line shown and its ticker: the owner's price alias of that line
    /// (#1034) stands in when the line's own insight says nothing.
    account_id: Option<i64>,
    line: Option<String>,
}

/// The ISIN the profiles recorded for a ticker.
async fn stored_isin(conn: &mut db::DbHandle<'_>, ticker: &str) -> db::Result<Option<String>> {
    if java_is_blank(ticker) {
        return Ok(None);
    }
    db::query_scalar(db::sql!(
        "SELECT isin FROM security_profile WHERE upper(ticker) = ?1 AND isin IS NOT NULL"
    ))
    .bind(ticker.to_uppercase())
    .fetch_optional(conn)
    .await
}

async fn insight(
    State(state): State<AppState>,
    auth: Auth,
    Path(ticker): Path<String>,
    Query(query): Query<InsightQuery>,
) -> AppResult<axum::Json<SecurityInsightResponse>> {
    let mut conn = state.db.pool_handle();
    // Checked before any lookup, so a line the caller cannot read is a 404 whatever it says.
    let followed = crate::ledger::price_alias::followed_for_chart(
        &mut conn,
        auth.member_id,
        &ticker,
        query.account_id,
        query.line.as_deref(),
    )
    .await?;
    let isin = stored_isin(&mut conn, &ticker).await?;
    let own = get_insight(
        &state.db,
        &state.accounts.analysis,
        state.market.yahoo(),
        &ticker,
        query.name.as_deref(),
        isin.as_deref(),
        state.clock.now(),
    )
    .await?;
    let Some(alias) =
        followed.filter(|_| own.asset_type == AssetType::Unknown && own.composition.is_none())
    else {
        return Ok(axum::Json(own));
    };
    // One hop: the followed instrument's own insight, under its own key.
    let target_isin = stored_isin(&mut conn, &alias.target).await?;
    let mut borrowed = get_insight(
        &state.db,
        &state.accounts.analysis,
        state.market.yahoo(),
        &alias.target,
        None,
        target_isin.as_deref(),
        state.clock.now(),
    )
    .await?;
    if borrowed.asset_type == AssetType::Unknown && borrowed.composition.is_none() {
        return Ok(axum::Json(own));
    }
    borrowed.ticker = own.ticker;
    borrowed.followed = Some(alias.target);
    Ok(axum::Json(borrowed))
}
