//! JustEtfClient + JustEtfLabels + JustEtfProvider: reads an ETF's TER, distribution policy,
//! replication, domicile, top holdings, country and sector breakdown from justETF by ISIN.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use chrono::NaiveDate;
use regex::Regex;
use reqwest::StatusCode;
use rust_decimal::Decimal;
use unicode_normalization::UnicodeNormalization;

use super::answer::{self, AnswerError};
use super::openfigi::is_isin;
use super::yahoo::{QUERY_VALUE, safe, transport_message};
use crate::http::body::{MAX_RESPONSE_BYTES, ReadBodyError, read_capped_text};
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::read_decimal;

const SOURCE: &str = "justETF";
const TIMEOUT: Duration = Duration::from_secs(15);
const TOP_COMPANIES: usize = 10;
const ISIN_TESTID: &str = "etf-profile-header_isin-value";

static AS_OF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"data-testid="tl_etf-holdings_reference-date"[^>]*>\s*As of\s*([0-9/]+)"#)
        .expect("regex")
});
static COUNTRY_ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?s)data-testid="tl_etf-holdings_countries_value_name"[^>]*>([^<]*)<.*?data-testid="tl_etf-holdings_countries_value_percentage"[^>]*>([^<]*)<"#,
    )
    .expect("regex")
});
static SECTOR_ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?s)data-testid="tl_etf-holdings_sectors_value_name"[^>]*>([^<]*)<.*?data-testid="tl_etf-holdings_sectors_value_percentage"[^>]*>([^<]*)<"#,
    )
    .expect("regex")
});
static COMPANY_ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)data-testid="etf-holdings_top-holdings_row">(.*?)</tr>"#).expect("regex")
});
static COMPANY_PCT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"data-testid="tl_etf-holdings_top-holdings_value_percentage"[^>]*>([^<]*)<"#)
        .expect("regex")
});
static COMPANY_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r">([^<>]{2,80})</a>|<td[^>]*>\s*([^<>]{2,80}?)\s*</td>").expect("regex")
});
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(-?[0-9]+(?:[.,][0-9]+)?)").expect("regex"));
static HTML_NUM_ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&#(?:x([0-9a-fA-F]+)|([0-9]+));").expect("regex"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistributionPolicy {
    Accumulating,
    Distributing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replication {
    Physical,
    Synthetic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightedSlice {
    pub label: String,
    pub percent: Decimal,
}

/// Two occurrences from a provider that shared the exact same raw label known to collide
/// between two distinct canonical sectors (e.g. Boursorama's "Biens de consommation cycliques"
/// for `consumer_cyclical` / `consumer_defensive`, or "Finance" for `financial_services` /
/// `real_estate`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousSectorCollision {
    pub raw_label: String,
    pub sector_a: String,
    pub sector_b: String,
    pub weights: [Decimal; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FundFacts {
    pub ter_percent: Option<Decimal>,
    pub distribution_policy: Option<DistributionPolicy>,
    pub replication: Option<Replication>,
    pub domicile_country_key: Option<String>,
    pub source: String,
}

impl FundFacts {
    pub fn is_empty(&self) -> bool {
        self.ter_percent.is_none()
            && self.distribution_policy.is_none()
            && self.replication.is_none()
            && self.domicile_country_key.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtfComposition {
    pub companies: Vec<WeightedSlice>,
    pub countries: Vec<WeightedSlice>,
    pub sectors: Vec<WeightedSlice>,
    pub source: String,
    pub as_of: Option<NaiveDate>,
    pub facts: Option<FundFacts>,
    pub index_name: Option<String>,
    pub investment_focus: Option<String>,
    /// Explicit "Other" / "Autres" weight removed while parsing countries, if the source published one.
    pub countries_other: Option<Decimal>,
    /// Explicit "Other" / "Autres" weight removed while parsing sectors, if the source published one.
    pub sectors_other: Option<Decimal>,
    /// Known duplicate-raw-label sector collisions awaiting disambiguation against a reference breakdown.
    pub ambiguous_sectors: Vec<AmbiguousSectorCollision>,
}

pub struct JustEtf {
    http: reqwest::Client,
    base_url: String,
}

impl JustEtf {
    pub fn new(http: reqwest::Client, base_url: &str) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    /// True only when `isin` has ISIN shape.
    pub fn supports(isin: Option<&str>) -> bool {
        isin.is_some_and(is_isin)
    }

    /// Fetches and parses the justETF profile page for `isin`.
    ///
    /// Returns `Ok(None)` when `isin` is invalid/unknown on justETF or the profile carries no
    /// breakdown or facts; returns `Err(AnswerError)` on transport/HTTP failures or unreadable
    /// breakdown rows.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "justetf"))]
    pub async fn fetch(&self, isin: &str) -> Result<Option<EtfComposition>, AnswerError> {
        if self.base_url.is_empty() || !is_isin(isin) {
            return Ok(None);
        }
        let url = format!(
            "{}/en/etf-profile.html?isin={}",
            self.base_url,
            percent_encoding::utf8_percent_encode(isin, QUERY_VALUE)
        );
        let response = self
            .http
            .get(url)
            .header("User-Agent", "Mozilla/5.0")
            .header("Accept-Language", "en")
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| {
                let msg = transport_message(&e);
                tracing::warn!("justETF fetch failed for {}: {msg}", safe(isin));
                AnswerError::Network(msg)
            })?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = answer::check(response)?;
        let html = match read_capped_text(response, MAX_RESPONSE_BYTES).await {
            Ok(html) => html,
            Err(ReadBodyError::Transport(e)) => {
                return Err(AnswerError::Network(transport_message(&e)));
            }
            Err(ReadBodyError::TooLarge { limit }) => {
                return Err(answer::unexpected(
                    SOURCE,
                    &format!("profile: more than {limit} bytes"),
                ));
            }
        };
        parse(&html, isin)
    }
}

/// Pure parser over the justETF profile HTML; verifies the page is actually about `isin`.
pub fn parse(html: &str, isin: &str) -> Result<Option<EtfComposition>, AnswerError> {
    if html.is_empty() || isin.is_empty() {
        return Ok(None);
    }
    let guard = format!("data-testid=\"{ISIN_TESTID}\">{isin}<");
    if !html.contains(&guard) {
        tracing::debug!("justETF: page is not about {} — refusing it", safe(isin));
        return Ok(None);
    }

    let (countries, countries_other) = parse_axis(html, "countries", &COUNTRY_ROW, country_key)?;
    let (sectors, sectors_other) = parse_axis(html, "sectors", &SECTOR_ROW, sector_key)?;
    let companies = parse_companies(html)?;
    let facts = parse_facts(html);
    let index_name = value(html, "tl_etf-basics_value_index-name");
    let investment_focus = value(html, "tl_etf-basics_value_investment-focus");

    if countries.is_empty() && sectors.is_empty() && companies.is_empty() && facts.is_empty() {
        return Ok(None);
    }
    Ok(Some(EtfComposition {
        companies,
        countries,
        sectors,
        source: SOURCE.to_owned(),
        as_of: parse_as_of(html),
        facts: (!facts.is_empty()).then_some(facts),
        index_name,
        investment_focus,
        countries_other,
        sectors_other,
        ambiguous_sectors: Vec::new(),
    }))
}

fn parse_facts(html: &str) -> FundFacts {
    FundFacts {
        ter_percent: value(html, "tl_etf-basics_value_ter")
            .as_deref()
            .and_then(parse_percent),
        distribution_policy: value(html, "tl_etf-basics_value_distribution-policy").map(|v| {
            if v.to_ascii_lowercase().starts_with("accum") {
                DistributionPolicy::Accumulating
            } else {
                DistributionPolicy::Distributing
            }
        }),
        replication: value(html, "tl_etf-basics_value_replication").map(|v| {
            if v.to_ascii_lowercase().starts_with("synth") {
                Replication::Synthetic
            } else {
                Replication::Physical
            }
        }),
        domicile_country_key: value(html, "tl_etf-basics_value_domicile-country")
            .as_deref()
            .and_then(country_key),
        source: SOURCE.to_owned(),
    }
}

fn parse_axis(
    html: &str,
    axis: &str,
    row: &Regex,
    to_key: impl Fn(&str) -> Option<String>,
) -> Result<(Vec<WeightedSlice>, Option<Decimal>), AnswerError> {
    let mut raw_entries: Vec<(String, String, Decimal)> = Vec::new();
    let mut raw_counts: HashMap<String, usize> = HashMap::new();
    let mut explicit_other = Decimal::ZERO;
    for (idx, cap) in row.captures_iter(html).enumerate() {
        let label = html_unescape(&cap[1]);
        let trimmed = label.trim();
        if trimmed.is_empty() {
            return Err(answer::unexpected(
                SOURCE,
                &format!("{axis}[{idx}]: blank label"),
            ));
        }
        let Some(pct) = parse_percent(&cap[2]) else {
            return Err(answer::unexpected(
                SOURCE,
                &format!("{axis}[{idx}]: unreadable percent"),
            ));
        };
        if pct <= Decimal::ZERO {
            continue;
        }
        if is_other(trimmed) {
            explicit_other += pct;
            continue;
        }
        let norm = normalize(trimmed);
        if norm.is_empty() {
            return Err(answer::unexpected(
                SOURCE,
                &format!("{axis}[{idx}]: blank label"),
            ));
        }
        *raw_counts.entry(norm.clone()).or_insert(0) += 1;
        raw_entries.push((trimmed.to_owned(), norm, pct));
    }

    let mut slices: Vec<WeightedSlice> = Vec::new();
    for (raw, norm, pct) in raw_entries {
        if raw_counts.get(&norm).copied().unwrap_or(0) > 1 {
            tracing::debug!(
                source = SOURCE,
                raw_label = raw.as_str(),
                "Duplicate raw label in justETF breakdown; routing to other"
            );
            add_weighted_slice(&mut slices, "other".to_owned(), pct);
            continue;
        }
        if let Some(key) = to_key(&raw) {
            // Distinct raw labels mapping to the same canonical key (e.g. "Technology" and
            // "Information Technology") are summed.
            add_weighted_slice(&mut slices, key, pct);
        }
    }
    let other = (explicit_other > Decimal::ZERO).then_some(explicit_other);
    Ok((slices, other))
}

fn add_weighted_slice(slices: &mut Vec<WeightedSlice>, label: String, pct: Decimal) {
    if let Some(existing) = slices.iter_mut().find(|s| s.label == label) {
        existing.percent += pct;
    } else {
        slices.push(WeightedSlice {
            label,
            percent: pct,
        });
    }
}

fn parse_companies(html: &str) -> Result<Vec<WeightedSlice>, AnswerError> {
    let mut out = Vec::new();
    for (idx, row) in COMPANY_ROW.captures_iter(html).enumerate() {
        let cell = &row[1];
        let (Some(p), Some(n)) = (COMPANY_PCT.captures(cell), COMPANY_NAME.captures(cell)) else {
            return Err(answer::unexpected(
                SOURCE,
                &format!("companies[{idx}]: missing name or percent"),
            ));
        };
        let raw_name = n.get(1).or_else(|| n.get(2)).map_or("", |m| m.as_str());
        let label = html_unescape(raw_name).trim().to_owned();
        let Some(percent) = parse_percent(&p[1]) else {
            return Err(answer::unexpected(
                SOURCE,
                &format!("companies[{idx}]: unreadable percent"),
            ));
        };
        if label.is_empty() {
            return Err(answer::unexpected(
                SOURCE,
                &format!("companies[{idx}]: blank name"),
            ));
        }
        if out.len() < TOP_COMPANIES {
            out.push(WeightedSlice { label, percent });
        }
    }
    Ok(out)
}

fn value(html: &str, test_id: &str) -> Option<String> {
    let needle = format!("data-testid=\"{test_id}\"");
    let (_, rest) = html.split_once(&needle)?;
    let (_, content) = rest.split_once('>')?;
    let (text, _) = content.split_once('<')?;
    let raw = html_unescape(text).trim().to_owned();
    (!raw.is_empty() && raw != "-").then_some(raw)
}

fn parse_percent(raw: &str) -> Option<Decimal> {
    let cap = NUMBER.captures(raw)?;
    let num = read_decimal::from_text(&cap[1].replace(',', "."))?;
    Some(set_scale(num, 2, HALF_UP))
}

fn parse_as_of(html: &str) -> Option<NaiveDate> {
    let cap = AS_OF.captures(html)?;
    NaiveDate::parse_from_str(&cap[1], "%d/%m/%Y").ok()
}

fn html_unescape(raw: &str) -> String {
    let decoded = HTML_NUM_ENTITY.replace_all(raw, |caps: &regex::Captures<'_>| {
        let code = if let Some(hex) = caps.get(1) {
            u32::from_str_radix(hex.as_str(), 16).ok()
        } else if let Some(dec) = caps.get(2) {
            dec.as_str().parse::<u32>().ok()
        } else {
            None
        };
        code.and_then(char::from_u32)
            .map_or_else(|| caps[0].to_owned(), |c| c.to_string())
    });
    decoded
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&nbsp;", "\u{00A0}")
}

/// JustEtfLabels.isOther: true for "Other" (and French/German equivalents) regardless of casing or
/// surrounding whitespace.
pub fn is_other(label: &str) -> bool {
    let norm = normalize(label);
    matches!(norm.as_str(), "other" | "autre" | "autres" | "sonstige")
}

/// JustEtfLabels.sectorKey: Morningstar key or normalized snake_case; None for blank.
pub fn sector_key(label: &str) -> Option<String> {
    let normalized = normalize(label);
    if normalized.is_empty() {
        return None;
    }
    let mapped = match normalized.as_str() {
        "technology"
        | "information technology"
        | "technologie"
        | "technologie de l'information" => "technology",
        "finance"
        | "financial"
        | "financials"
        | "financial services"
        | "finanzen"
        | "finanzdienstleistungen"
        | "services financiers" => "financial_services",
        "healthcare" | "health care" | "health" | "gesundheitswesen" | "gesundheit" | "sante"
        | "soins de sante" => "healthcare",
        "industrials" | "industrial" | "industrie" | "produits industriels" => "industrials",
        "consumer discretionary"
        | "consumer cyclical"
        | "consumer cyclicals"
        | "consumer services"
        | "zyklische konsumguter"
        | "nicht-basiskonsumguter"
        | "zyklischer konsum"
        | "consommation cyclique"
        | "consommation discretionnaire" => "consumer_cyclical",
        // "Consumer Goods" spans both cyclical and defensive goods; route to "other" rather than
        // misclassifying defensive staples as cyclical.
        "consumer goods" => "other",
        "consumer staples"
        | "consumer defensive"
        | "consumer non-cyclicals"
        | "consumer non-cyclical"
        | "basiskonsumguter"
        | "nicht-zyklische konsumguter"
        | "consommation defensive"
        | "consommation de base" => "consumer_defensive",
        "telecommunication"
        | "telecommunications"
        | "telecom"
        | "telecoms"
        | "communication"
        | "communications"
        | "communication services"
        | "kommunikation"
        | "kommunikationsdienste"
        | "telekommunikation"
        | "services de communication" => "communication_services",
        "utilities" | "versorger" | "services publics" | "services aux collectivites" => {
            "utilities"
        }
        "energy" | "energie" => "energy",
        "basic materials" | "basic material" | "materials" | "material" | "grundstoffe"
        | "rohstoffe" | "materiaux" | "materiaux de base" => "basic_materials",
        "real estate" | "immobilien" | "immobilier" => "real_estate",
        _ => {
            tracing::debug!(
                source = SOURCE,
                raw_label = label.trim(),
                "Unrecognized sector label"
            );
            return Some(normalized.replace(' ', "_"));
        }
    };
    Some(mapped.to_owned())
}

const BROAD_INDICES: &[(&str, &str)] = &[
    ("msci emerging markets", "IE00BKM4GZ66"), // iShares Core MSCI EM IMI UCITS ETF
    ("msci em", "IE00BKM4GZ66"),               // iShares Core MSCI EM IMI UCITS ETF
    ("msci all country world (acwi)", "IE00B6R52259"), // iShares MSCI ACWI UCITS ETF
    ("msci all country world", "IE00B6R52259"), // iShares MSCI ACWI UCITS ETF
    ("msci acwi", "IE00B6R52259"),             // iShares MSCI ACWI UCITS ETF
    ("ftse all-world", "IE00BK5BQT80"),        // Vanguard FTSE All-World UCITS ETF
    ("ftse all world", "IE00BK5BQT80"),        // Vanguard FTSE All-World UCITS ETF
    ("msci world", "IE00B4L5Y983"),            // iShares Core MSCI World UCITS ETF
    ("s&p 500", "IE00B5BMR087"),               // iShares Core S&P 500 UCITS ETF
    ("s&p500", "IE00B5BMR087"),                // iShares Core S&P 500 UCITS ETF
    ("nasdaq-100", "IE00B53SZB19"),            // iShares Nasdaq 100 UCITS ETF
    ("nasdaq 100", "IE00B53SZB19"),            // iShares Nasdaq 100 UCITS ETF
    ("euro stoxx 50", "IE00B53L3W79"),         // iShares Core EURO STOXX 50 UCITS ETF
    ("stoxx europe 600", "LU0908500753"),      // Amundi Core Stoxx Europe 600 UCITS ETF
    ("msci europe", "IE00B4K48X80"),           // iShares Core MSCI Europe UCITS ETF
    ("cac 40", "FR0007052782"),                // Amundi CAC 40 UCITS ETF Dist (physical)
    ("cac40", "FR0007052782"),                 // Amundi CAC 40 UCITS ETF Dist (physical)
    ("msci japan", "IE00B4L5YX21"),            // iShares Core MSCI Japan IMI UCITS ETF
    ("topix", "IE00B4L5YX21"),                 // iShares Core MSCI Japan IMI UCITS ETF
];

fn focus_is_broad_equity(focus: &str) -> bool {
    let norm = normalize(focus);
    if norm.is_empty() {
        return true;
    }
    let segments: Vec<&str> = norm
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if segments.first() != Some(&"equity") {
        return false;
    }
    segments[1..].iter().all(|seg| {
        matches!(
            *seg,
            "world"
                | "global"
                | "developed markets"
                | "all country"
                | "united states"
                | "usa"
                | "us"
                | "north america"
                | "europe"
                | "eurozone"
                | "euro zone"
                | "emu"
                | "france"
                | "emerging markets"
                | "japan"
                | "social/environmental"
                | "esg"
                | "sri"
                | "climate"
                | "sustainable"
                | "sustainability"
                | "large cap"
                | "large & mid cap"
                | "all cap"
        )
    })
}

fn is_neutral_index_token(token: &str, next: Option<&str>) -> bool {
    if token == "ex" || token.starts_with("ex-") || token == "excl" || token == "excluding" {
        return false;
    }
    if token == "eu" {
        return matches!(
            next,
            Some("ctb" | "pab" | "climate" | "paris" | "paris-aligned")
        );
    }
    matches!(
        token,
        "index"
            | "net"
            | "gross"
            | "total"
            | "return"
            | "total-return"
            | "net-return"
            | "price"
            | "nr"
            | "ntr"
            | "tr"
            | "gtr"
            | "pr"
            | "gr"
            | "standard"
            | "imi"
            | "investable"
            | "market"
            | "broad"
            | "ucits"
            | "dr"
            | "usd"
            | "eur"
            | "gbp"
            | "chf"
            | "jpy"
            | "cad"
            | "aud"
            | "hedged"
            | "unhedged"
            | "eur-hedged"
            | "usd-hedged"
            | "gbp-hedged"
            | "chf-hedged"
            | "currency"
            | "to"
            | "in"
            | "monthly"
            | "daily"
            | "esg"
            | "sri"
            | "ctb"
            | "pab"
            | "eu-ctb"
            | "eu-pab"
            | "screened"
            | "climate"
            | "transition"
            | "paris"
            | "aligned"
            | "paris-aligned"
            | "benchmark"
            | "universal"
            | "enhanced"
            | "sustainability"
            | "sustainable"
            | "filtered"
            | "select"
    )
}

/// Maps an exact broad tracked equity index name to a widely-published physical reference ETF ISIN
/// when a synthetic swap ETF (e.g. PEA unfunded swap) publishes no holdings or exposes its
/// substitution basket.
///
/// Rejects non-equity funds, sector/regional/exclusion (`ex`, `ex-`)/factor/thematic sub-indices,
/// and any `investment_focus` naming a sector or non-broad strategy; only neutral suffixes
/// (`net`, `nr`, `tr`, `usd`, `eur`, `hedged`, `esg`, `sri`, `ctb`, `pab`, `imi`, `ucits`, …) are
/// accepted after the canonical index prefix.
pub fn proxy_isin_for_index(
    index_name: Option<&str>,
    investment_focus: Option<&str>,
) -> Option<&'static str> {
    if let Some(focus) = investment_focus
        && !focus_is_broad_equity(focus)
    {
        return None;
    }
    let idx = index_name.map_or_default(normalize);
    if idx.is_empty() {
        return None;
    }
    let (rest, isin) = BROAD_INDICES.iter().find_map(|&(prefix, isin)| {
        let rest = idx.strip_prefix(prefix)?;
        if rest.is_empty() || rest.starts_with(|c: char| !c.is_alphanumeric()) {
            Some((rest, isin))
        } else {
            None
        }
    })?;
    let tokens: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | '/' | '|' | ':'))
        .filter(|t| !t.is_empty())
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        if !is_neutral_index_token(token, tokens.get(i + 1).copied()) {
            return None;
        }
    }
    Some(isin)
}

/// JustEtfLabels.countryKey: ISO 3166-1 alpha-2 code for an English country name, or None.
pub fn country_key(english_label: &str) -> Option<String> {
    let normalized = normalize(english_label);
    if normalized.is_empty() {
        return None;
    }
    if let Some(code) = COUNTRIES.get(normalized.as_str()) {
        Some((*code).to_owned())
    } else {
        tracing::debug!(
            source = SOURCE,
            raw_label = english_label.trim(),
            "Unrecognized country label"
        );
        None
    }
}

fn normalize(s: &str) -> String {
    let stripped: String = s
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c) && !matches!(*c, '®' | '™'))
        .collect();
    stripped
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static COUNTRIES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("afghanistan", "AF"),
        ("aland islands", "AX"),
        ("albania", "AL"),
        ("algeria", "DZ"),
        ("american samoa", "AS"),
        ("andorra", "AD"),
        ("angola", "AO"),
        ("anguilla", "AI"),
        ("antarctica", "AQ"),
        ("antigua & barbuda", "AG"),
        ("antigua and barbuda", "AG"),
        ("argentina", "AR"),
        ("armenia", "AM"),
        ("aruba", "AW"),
        ("australia", "AU"),
        ("austria", "AT"),
        ("azerbaijan", "AZ"),
        ("bahamas", "BS"),
        ("bahrain", "BH"),
        ("bangladesh", "BD"),
        ("barbados", "BB"),
        ("belarus", "BY"),
        ("belgium", "BE"),
        ("belize", "BZ"),
        ("benin", "BJ"),
        ("bermuda", "BM"),
        ("bhutan", "BT"),
        ("bolivia", "BO"),
        ("bosnia & herzegovina", "BA"),
        ("bosnia and herzegovina", "BA"),
        ("botswana", "BW"),
        ("bouvet island", "BV"),
        ("brazil", "BR"),
        ("british indian ocean territory", "IO"),
        ("british virgin islands", "VG"),
        ("brunei", "BN"),
        ("bulgaria", "BG"),
        ("burkina faso", "BF"),
        ("burundi", "BI"),
        ("cambodia", "KH"),
        ("cameroon", "CM"),
        ("canada", "CA"),
        ("cape verde", "CV"),
        ("caribbean netherlands", "BQ"),
        ("cayman islands", "KY"),
        ("central african republic", "CF"),
        ("chad", "TD"),
        ("chile", "CL"),
        ("china", "CN"),
        ("china (mainland)", "CN"),
        ("christmas island", "CX"),
        ("cocos (keeling) islands", "CC"),
        ("colombia", "CO"),
        ("comoros", "KM"),
        ("congo - brazzaville", "CG"),
        ("congo - kinshasa", "CD"),
        ("cook islands", "CK"),
        ("costa rica", "CR"),
        ("cote d'ivoire", "CI"),
        ("ivory coast", "CI"),
        ("croatia", "HR"),
        ("cuba", "CU"),
        ("curacao", "CW"),
        ("cyprus", "CY"),
        ("czechia", "CZ"),
        ("czech republic", "CZ"),
        ("denmark", "DK"),
        ("djibouti", "DJ"),
        ("dominica", "DM"),
        ("dominican republic", "DO"),
        ("ecuador", "EC"),
        ("egypt", "EG"),
        ("el salvador", "SV"),
        ("equatorial guinea", "GQ"),
        ("eritrea", "ER"),
        ("estonia", "EE"),
        ("eswatini", "SZ"),
        ("ethiopia", "ET"),
        ("falkland islands", "FK"),
        ("faroe islands", "FO"),
        ("fiji", "FJ"),
        ("finland", "FI"),
        ("france", "FR"),
        ("french guiana", "GF"),
        ("french polynesia", "PF"),
        ("french southern territories", "TF"),
        ("gabon", "GA"),
        ("gambia", "GM"),
        ("georgia", "GE"),
        ("germany", "DE"),
        ("ghana", "GH"),
        ("gibraltar", "GI"),
        ("great britain", "GB"),
        ("greece", "GR"),
        ("greenland", "GL"),
        ("grenada", "GD"),
        ("guadeloupe", "GP"),
        ("guam", "GU"),
        ("guatemala", "GT"),
        ("guernsey", "GG"),
        ("guinea", "GN"),
        ("guinea-bissau", "GW"),
        ("guyana", "GY"),
        ("haiti", "HT"),
        ("heard & mcdonald islands", "HM"),
        ("honduras", "HN"),
        ("hong kong", "HK"),
        ("hong kong (sar)", "HK"),
        ("hong kong sar", "HK"),
        ("hong kong sar china", "HK"),
        ("hungary", "HU"),
        ("iceland", "IS"),
        ("india", "IN"),
        ("indonesia", "ID"),
        ("iran", "IR"),
        ("iraq", "IQ"),
        ("ireland", "IE"),
        ("isle of man", "IM"),
        ("israel", "IL"),
        ("italy", "IT"),
        ("jamaica", "JM"),
        ("japan", "JP"),
        ("jersey", "JE"),
        ("jordan", "JO"),
        ("kazakhstan", "KZ"),
        ("kenya", "KE"),
        ("kiribati", "KI"),
        ("kuwait", "KW"),
        ("kyrgyzstan", "KG"),
        ("laos", "LA"),
        ("latvia", "LV"),
        ("lebanon", "LB"),
        ("lesotho", "LS"),
        ("liberia", "LR"),
        ("libya", "LY"),
        ("liechtenstein", "LI"),
        ("lithuania", "LT"),
        ("luxembourg", "LU"),
        ("macao", "MO"),
        ("macau", "MO"),
        ("macao sar china", "MO"),
        ("madagascar", "MG"),
        ("malawi", "MW"),
        ("malaysia", "MY"),
        ("maldives", "MV"),
        ("mali", "ML"),
        ("malta", "MT"),
        ("marshall islands", "MH"),
        ("martinique", "MQ"),
        ("mauritania", "MR"),
        ("mauritius", "MU"),
        ("mayotte", "YT"),
        ("mexico", "MX"),
        ("micronesia", "FM"),
        ("moldova", "MD"),
        ("monaco", "MC"),
        ("mongolia", "MN"),
        ("montenegro", "ME"),
        ("montserrat", "MS"),
        ("morocco", "MA"),
        ("mozambique", "MZ"),
        ("myanmar (burma)", "MM"),
        ("namibia", "NA"),
        ("nauru", "NR"),
        ("nepal", "NP"),
        ("netherlands", "NL"),
        ("new caledonia", "NC"),
        ("new zealand", "NZ"),
        ("nicaragua", "NI"),
        ("niger", "NE"),
        ("nigeria", "NG"),
        ("niue", "NU"),
        ("norfolk island", "NF"),
        ("north korea", "KP"),
        ("north macedonia", "MK"),
        ("northern mariana islands", "MP"),
        ("norway", "NO"),
        ("oman", "OM"),
        ("pakistan", "PK"),
        ("palau", "PW"),
        ("palestinian territories", "PS"),
        ("panama", "PA"),
        ("papua new guinea", "PG"),
        ("paraguay", "PY"),
        ("peru", "PE"),
        ("philippines", "PH"),
        ("pitcairn islands", "PN"),
        ("poland", "PL"),
        ("portugal", "PT"),
        ("puerto rico", "PR"),
        ("qatar", "QA"),
        ("reunion", "RE"),
        ("romania", "RO"),
        ("russia", "RU"),
        ("russian federation", "RU"),
        ("rwanda", "RW"),
        ("samoa", "WS"),
        ("san marino", "SM"),
        ("sao tome & principe", "ST"),
        ("saudi arabia", "SA"),
        ("senegal", "SN"),
        ("serbia", "RS"),
        ("seychelles", "SC"),
        ("sierra leone", "SL"),
        ("singapore", "SG"),
        ("sint maarten", "SX"),
        ("slovakia", "SK"),
        ("slovenia", "SI"),
        ("solomon islands", "SB"),
        ("somalia", "SO"),
        ("south africa", "ZA"),
        ("south georgia & south sandwich islands", "GS"),
        ("south korea", "KR"),
        ("korea", "KR"),
        ("korea, republic of", "KR"),
        ("republic of korea", "KR"),
        ("south sudan", "SS"),
        ("spain", "ES"),
        ("sri lanka", "LK"),
        ("st. barthelemy", "BL"),
        ("st. helena", "SH"),
        ("st. kitts & nevis", "KN"),
        ("st. lucia", "LC"),
        ("st. martin", "MF"),
        ("st. pierre & miquelon", "PM"),
        ("st. vincent & grenadines", "VC"),
        ("sudan", "SD"),
        ("suriname", "SR"),
        ("svalbard & jan mayen", "SJ"),
        ("sweden", "SE"),
        ("switzerland", "CH"),
        ("syria", "SY"),
        ("taiwan", "TW"),
        ("taiwan, china", "TW"),
        ("taiwan, province of china", "TW"),
        ("tajikistan", "TJ"),
        ("tanzania", "TZ"),
        ("thailand", "TH"),
        ("timor-leste", "TL"),
        ("togo", "TG"),
        ("tokelau", "TK"),
        ("tonga", "TO"),
        ("trinidad & tobago", "TT"),
        ("trinidad and tobago", "TT"),
        ("tunisia", "TN"),
        ("turkiye", "TR"),
        ("turkey", "TR"),
        ("turkmenistan", "TM"),
        ("turks & caicos islands", "TC"),
        ("tuvalu", "TV"),
        ("u.s. outlying islands", "UM"),
        ("u.s. virgin islands", "VI"),
        ("uganda", "UG"),
        ("ukraine", "UA"),
        ("united arab emirates", "AE"),
        ("uae", "AE"),
        ("united kingdom", "GB"),
        ("uk", "GB"),
        ("u.k.", "GB"),
        ("united states", "US"),
        ("united states of america", "US"),
        ("u.s.", "US"),
        ("u.s.a.", "US"),
        ("usa", "US"),
        ("uruguay", "UY"),
        ("uzbekistan", "UZ"),
        ("vanuatu", "VU"),
        ("vatican city", "VA"),
        ("venezuela", "VE"),
        ("vietnam", "VN"),
        ("viet nam", "VN"),
        ("virgin islands (british)", "VG"),
        ("wallis & futuna", "WF"),
        ("western sahara", "EH"),
        ("yemen", "YE"),
        ("zambia", "ZM"),
        ("zimbabwe", "ZW"),
    ])
});
