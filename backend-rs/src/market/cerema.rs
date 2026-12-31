//! Cerema DV3F open data: comparable property sales (CeremaDv3fValuationProvider).

use std::time::Duration;

use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::answer::{self, AnswerError};
use super::num::json_i64;
use super::yahoo::{QUERY_VALUE, transport_message};
use crate::http::body::MAX_RESPONSE_BYTES;
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::ledger::model::ValuationConfidence;
use crate::read_decimal;

pub const PROVIDER_NAME: &str = "CEREMA_DV3F";

const TIMEOUT: Duration = Duration::from_secs(15);
const UNCOVERED_DEPARTMENTS: [&str; 4] = ["57", "67", "68", "976"];
const LOW_CONFIDENCE_SAMPLE: i32 = 15;
const MEDIUM_CONFIDENCE_SAMPLE: i32 = 50;
const MAX_ROOM_SERIES: i16 = 5;
const MIN_ROOM_SERIES_SAMPLE: i32 = 20;

/// Physical nature of a property (PropertyKind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PropertyKind {
    House,
    Apartment,
    Building,
    Land,
    Parking,
    Commercial,
}

impl PropertyKind {
    pub fn is_estimable(self) -> bool {
        matches!(self, Self::House | Self::Apartment)
    }

    /// Lenient parse of real_estate_metadata.property_type (including historical French labels).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_uppercase().as_str() {
            "HOUSE" | "MAISON" | "VILLA" => Some(Self::House),
            "APARTMENT" | "APPARTEMENT" | "APPART" | "FLAT" | "STUDIO" => Some(Self::Apartment),
            "BUILDING" | "IMMEUBLE" => Some(Self::Building),
            "LAND" | "TERRAIN" => Some(Self::Land),
            "PARKING" | "GARAGE" | "BOX" => Some(Self::Parking),
            "COMMERCIAL" | "COMMERCE" | "LOCAL_COMMERCIAL" | "BUREAU" | "OFFICE" => {
                Some(Self::Commercial)
            }
            _ => None,
        }
    }
}

/// CeremaDv3fValuationProvider.ValuationInput.
#[derive(Debug, Clone, PartialEq)]
pub struct ValuationInput {
    pub insee_code: Option<String>,
    pub department_code: Option<String>,
    pub country_code: Option<String>,
    pub kind: Option<PropertyKind>,
    pub living_area: Option<Decimal>,
    pub land_area: Option<Decimal>,
    pub rooms: Option<i16>,
    pub construction_year: Option<i16>,
    pub latitude: Option<Decimal>,
    pub longitude: Option<Decimal>,
}

/// CeremaDv3fValuationProvider.ValuationResult.
#[derive(Debug, Clone, PartialEq)]
pub struct ValuationResult {
    pub estimated_value: Decimal,
    pub low_value: Option<Decimal>,
    pub high_value: Option<Decimal>,
    pub price_per_sqm: Decimal,
    pub sample_size: Option<i32>,
    pub confidence: ValuationConfidence,
    pub source_year: Option<i16>,
    pub scale: String,
}

/// The yearly indicators of one area, oldest first: a column by figure and kind of home, null
/// where too few were sold.
#[derive(Deserialize)]
struct Indicators {
    results: Vec<Map<String, Value>>,
}

pub struct CeremaDv3f {
    http: reqwest::Client,
    base_url: String,
}

impl CeremaDv3f {
    pub fn new(http: reqwest::Client, base_url: &str) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
        }
    }

    /// True when DVF covers the area and the property has an estimable kind and positive area.
    pub fn supports(input: &ValuationInput) -> bool {
        if input.kind.is_none_or(|k| !k.is_estimable()) {
            return false;
        }
        if let Some(country) = input.country_code.as_deref()
            && !country.eq_ignore_ascii_case("FR")
        {
            return false;
        }
        if input
            .insee_code
            .as_deref()
            .is_none_or(|c| c.trim().is_empty())
        {
            return false;
        }
        if input.living_area.is_none_or(|a| a <= Decimal::ZERO) {
            return false;
        }
        if let Some(dept) = input.department_code.as_deref()
            && UNCOVERED_DEPARTMENTS.contains(&dept)
        {
            return false;
        }
        true
    }

    /// Commune median first, falling back to department (marked LOW confidence) when empty.
    #[tracing::instrument(name = "market", skip_all, fields(provider = "cerema"))]
    pub async fn estimate(
        &self,
        input: &ValuationInput,
    ) -> Result<Option<ValuationResult>, AnswerError> {
        if !Self::supports(input) {
            return Ok(None);
        }
        let insee = input.insee_code.as_deref().unwrap_or_default();
        if let Some(commune) = self
            .fetch_and_build("communes", insee, input, false)
            .await?
        {
            return Ok(Some(commune));
        }
        let Some(department) = input.department_code.as_deref() else {
            return Ok(None);
        };
        tracing::debug!("No usable commune median — falling back to the department");
        self.fetch_and_build("departements", department, input, true)
            .await
    }

    async fn fetch_and_build(
        &self,
        scale: &str,
        code: &str,
        input: &ValuationInput,
        degraded: bool,
    ) -> Result<Option<ValuationResult>, AnswerError> {
        let Indicators { results } = self.fetch(scale, code).await.inspect_err(|e| {
            tracing::warn!("Cerema DV3F {scale} failed: {e}");
        })?;
        for row in results.iter().rev() {
            if let Some(built) = build(row, input, scale, degraded)? {
                return Ok(Some(built));
            }
        }
        // Too few sales is a null median. No row naming the column is another shape.
        if let Some(last) = results.last()
            && let Some(series) = series_for(input, last)?
        {
            let column = format!("pxm2_median_{series}");
            if !results.iter().any(|row| row.contains_key(&column)) {
                return Err(answer::unexpected(
                    PROVIDER_NAME,
                    &format!("results[]: missing field `{column}`"),
                ));
            }
        }
        Ok(None)
    }

    async fn fetch(&self, scale: &str, code: &str) -> Result<Indicators, AnswerError> {
        let url = format!(
            "{}/indicateurs/dv3f/prix/annuel/?echelle={}&code={}",
            self.base_url,
            percent_encoding::utf8_percent_encode(scale, QUERY_VALUE),
            percent_encoding::utf8_percent_encode(code, QUERY_VALUE),
        );
        let response = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(|e| AnswerError::Network(transport_message(&e)))?;
        answer::read(PROVIDER_NAME, response, MAX_RESPONSE_BYTES).await
    }
}

/// The valuation one year's row gives, None when too few homes were sold.
fn build(
    row: &Map<String, Value>,
    input: &ValuationInput,
    scale: &str,
    degraded: bool,
) -> Result<Option<ValuationResult>, AnswerError> {
    let (Some(series), Some(area)) = (series_for(input, row)?, input.living_area) else {
        return Ok(None);
    };
    let median = decimal(row, &format!("pxm2_median_{series}"))?;
    let Some(median) = median.filter(|v| *v > Decimal::ZERO) else {
        return Ok(None);
    };
    let sample = integer(row, &format!("nbtrans_{series}"))?;
    let q25 = decimal(row, &format!("pxm2_q25_{series}"))?;
    let q75 = decimal(row, &format!("pxm2_q75_{series}"))?;
    let confidence = confidence_for(sample, degraded);

    Ok(Some(ValuationResult {
        estimated_value: scale2(median * area),
        low_value: q25.map(|q| scale2(q * area)),
        high_value: q75.map(|q| scale2(q * area)),
        price_per_sqm: median,
        sample_size: sample,
        confidence,
        source_year: short_value(row, "annee"),
        scale: scale.to_owned(),
    }))
}

fn series_for(
    input: &ValuationInput,
    row: &Map<String, Value>,
) -> Result<Option<String>, AnswerError> {
    Ok(match input.kind {
        Some(PropertyKind::House) => Some("cod111".to_owned()),
        Some(PropertyKind::Apartment) => {
            if let Some(rooms) = input.rooms.filter(|r| *r > 0) {
                let bucket = rooms.min(MAX_ROOM_SERIES);
                let room_series = format!("cod121x{bucket}");
                let room_sample = integer(row, &format!("nbtrans_{room_series}"))?;
                let room_median = decimal(row, &format!("pxm2_median_{room_series}"))?;
                if room_median.is_some_and(|m| m > Decimal::ZERO)
                    && room_sample.is_some_and(|s| s >= MIN_ROOM_SERIES_SAMPLE)
                {
                    return Ok(Some(room_series));
                }
            }
            Some("cod121".to_owned())
        }
        _ => None,
    })
}

fn confidence_for(sample: Option<i32>, degraded: bool) -> ValuationConfidence {
    if degraded {
        return ValuationConfidence::Low;
    }
    match sample {
        None => ValuationConfidence::Low,
        Some(n) if n < LOW_CONFIDENCE_SAMPLE => ValuationConfidence::Low,
        Some(n) if n < MEDIUM_CONFIDENCE_SAMPLE => ValuationConfidence::Medium,
        Some(_) => ValuationConfidence::High,
    }
}

fn scale2(value: Decimal) -> Decimal {
    set_scale(value, 2, HALF_UP)
}

/// A column's number, None when it is null or absent. Anything else is another shape.
fn number<'a>(row: &'a Map<String, Value>, field: &str) -> Result<Option<&'a Value>, AnswerError> {
    match row.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value @ Value::Number(_)) => Ok(Some(value)),
        Some(_) => Err(answer::unexpected(
            PROVIDER_NAME,
            &format!("results[].{field}: unexpected value"),
        )),
    }
}

fn decimal(row: &Map<String, Value>, field: &str) -> Result<Option<Decimal>, AnswerError> {
    Ok(number(row, field)?.and_then(read_decimal::from_json_number))
}

fn integer(row: &Map<String, Value>, field: &str) -> Result<Option<i32>, AnswerError> {
    Ok(number(row, field)?
        .and_then(json_i64)
        .and_then(|v| i32::try_from(v).ok()))
}

fn short_value(row: &Map<String, Value>, field: &str) -> Option<i16> {
    let node = row.get(field)?;
    if let Some(s) = node.as_str() {
        return s.trim().parse().ok();
    }
    json_i64(node).and_then(|v| i16::try_from(v).ok())
}
