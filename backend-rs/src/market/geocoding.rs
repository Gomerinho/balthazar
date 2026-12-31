//! IGN Géoplateforme geocoding (GeocodingPort, GeoplateformeGeocoder): address search over the
//! BAN index. An outage is no results, never an error.

use std::time::Duration;

use rust_decimal::Decimal;
use serde::Deserialize;

use super::answer::{self, AnswerError, Exact, Row};
use super::yahoo::{QUERY_VALUE, transport_message};
use crate::http::body::MAX_RESPONSE_BYTES;

const PROVIDER: &str = "The geocoder";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LIMIT: i64 = 10;

/// GeocodingPort.GeocodeResult.
#[derive(Debug, Clone, PartialEq)]
pub struct GeocodeResult {
    pub label: Option<String>,
    pub score: Option<Decimal>,
    pub latitude: Option<Decimal>,
    pub longitude: Option<Decimal>,
    pub insee_code: Option<String>,
    pub postcode: Option<String>,
    pub city: Option<String>,
    pub ban_id: Option<String>,
}

/// Two-character metropolitan department code, or three characters overseas (97x).
pub fn department_code_from_insee(code: &str) -> Option<String> {
    let mut chars = code.chars();
    let c1 = chars.next()?;
    let c2 = chars.next()?;
    if c1 == '9'
        && c2 == '7'
        && let Some(c3) = chars.next()
    {
        return Some([c1, c2, c3].into_iter().collect());
    }
    Some([c1, c2].into_iter().collect())
}

impl GeocodeResult {}

/// geocode(query): best single address match.
#[tracing::instrument(name = "market", skip_all, fields(provider = "geocoding"))]
pub async fn geocode(http: &reqwest::Client, base_url: &str, query: &str) -> Option<GeocodeResult> {
    search(http, base_url, query, 1).await.into_iter().next()
}

/// autocomplete(query, limit): up to limit (clamped to 1..10) addresses.
#[tracing::instrument(name = "market", skip_all, fields(provider = "geocoding"))]
pub async fn autocomplete(
    http: &reqwest::Client,
    base_url: &str,
    query: &str,
    limit: i64,
) -> Vec<GeocodeResult> {
    search(http, base_url, query, limit.clamp(1, MAX_LIMIT)).await
}

async fn search(
    http: &reqwest::Client,
    base_url: &str,
    query: &str,
    limit: i64,
) -> Vec<GeocodeResult> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let url = format!(
        "{}/search?q={}&limit={limit}&index=address&returntruegeometry=false",
        base_url.trim_end_matches('/'),
        percent_encoding::utf8_percent_encode(query, QUERY_VALUE)
    );
    let response = http
        .get(url)
        .header("Accept", "application/json")
        .timeout(TIMEOUT)
        .send()
        .await;
    let read = match response {
        Ok(response) => answer::read(PROVIDER, response, MAX_RESPONSE_BYTES).await,
        Err(e) => Err(AnswerError::Network(transport_message(&e))),
    };
    match read.and_then(|Answer { features }| answer::rows(PROVIDER, "features", features)) {
        Ok(features) => features.into_iter().map(to_result).collect(),
        Err(e) => {
            tracing::warn!("Geocoding failed: {e}");
            Vec::new()
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    features: Vec<Row<Feature>>,
}

#[derive(Deserialize)]
struct Feature {
    geometry: Point,
    properties: Address,
}

/// Longitude, then latitude.
#[derive(Deserialize)]
struct Point {
    coordinates: (Exact, Exact),
}

/// Without its score, a poor match would be valued like a good one.
#[derive(Deserialize)]
struct Address {
    label: String,
    score: Exact,
    citycode: String,
    postcode: Option<String>,
    city: Option<String>,
    #[serde(rename = "banId")]
    ban_id: Option<String>,
}

fn to_result(
    Feature {
        geometry,
        properties,
    }: Feature,
) -> GeocodeResult {
    let (longitude, latitude) = geometry.coordinates;
    GeocodeResult {
        label: Some(properties.label),
        score: Some(properties.score.0),
        latitude: Some(latitude.0),
        longitude: Some(longitude.0),
        insee_code: Some(properties.citycode),
        postcode: properties.postcode,
        city: properties.city,
        ban_id: properties.ban_id,
    }
}
