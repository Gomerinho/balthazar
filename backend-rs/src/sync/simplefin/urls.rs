//! SimplefinUrls: a setup token becomes a claim URL, an access URL a credential-free accounts
//! request. Both must point at SimpleFIN Bridge, so a pasted token or a claim response cannot
//! make Picsou call any other host.

use base64::Engine;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, general_purpose};
use chrono::NaiveDate;
use url::Url;

use super::java_uri::{self, JavaUri, percent_decode_lossy};
use crate::ledger::sync_error::SyncError;
use crate::ledger::sync_values::{java_is_blank, java_trim};

pub const BRIDGE_HOST: &str = "beta-bridge.simplefin.org";
pub const MAX_TOKEN_CHARS: usize = 4096;
const MAX_ACCESS_URL_CHARS: usize = 8192;

const NOT_A_TOKEN: &str = "That does not look like a SimpleFIN setup token.";
const MISSING_CREDENTIALS: &str = "The SimpleFIN access URL is missing its credentials.";

/// Java's Base64 decoders: padding optional, trailing bits not checked.
const LENIENT: GeneralPurposeConfig = GeneralPurposeConfig::new()
    .with_decode_allow_trailing_bits(true)
    .with_decode_padding_mode(DecodePaddingMode::Indifferent);
const STANDARD: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::STANDARD, LENIENT);
const URL_SAFE: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::URL_SAFE, LENIENT);

/// The accounts URL without user info, and the Basic header that carries it.
#[derive(Debug, Clone)]
pub struct AccountsRequest {
    pub url: Url,
    pub authorization: String,
}

pub fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

/// The decoded claim URL. Accepts a raw https:// URL as well as Base64.
pub fn claim_url(setup_token: &str) -> Result<Url, SyncError> {
    if java_is_blank(setup_token) {
        return Err(SyncError::uncoded("A SimpleFIN setup token is required."));
    }
    let trimmed = java_trim(setup_token);
    if utf16_len(trimmed) > MAX_TOKEN_CHARS {
        return Err(SyncError::uncoded(
            "That SimpleFIN setup token is too long.",
        ));
    }
    let raw = trimmed
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    let decoded = if raw {
        trimmed.to_owned()
    } else {
        decode_token(trimmed)?
    };
    let uri = parse(&decoded)?;
    assert_https(&uri, false)?;
    dispatch_url(&uri, uri.raw_path.as_deref(), uri.raw_query.as_deref())
}

/// Validates an access URL and returns it trimmed when it is safe to store.
pub fn require_access_url(access_url: &str) -> Result<String, SyncError> {
    access_target(access_url, None)?;
    Ok(java_trim(access_url).to_owned())
}

/// The accounts request for a stored access URL, from the given date (inclusive).
pub fn accounts_request(access_url: &str, start: NaiveDate) -> Result<AccountsRequest, SyncError> {
    access_target(access_url, Some(start))
}

fn access_target(access_url: &str, start: Option<NaiveDate>) -> Result<AccountsRequest, SyncError> {
    if java_is_blank(access_url) {
        return Err(SyncError::uncoded(
            "The SimpleFIN access URL is missing. Connect again with a new setup token.",
        ));
    }
    let trimmed = java_trim(access_url);
    if utf16_len(trimmed) > MAX_ACCESS_URL_CHARS {
        return Err(SyncError::uncoded("The SimpleFIN access URL is too long."));
    }
    let uri = parse(trimmed)?;
    assert_https(&uri, true)?;
    let user_info = uri.raw_user_info.as_deref().unwrap_or_default();
    let (username, password) = match user_info.split_once(':') {
        Some((user, pass)) if !user.is_empty() && !pass.is_empty() => (user, pass),
        _ => return Err(SyncError::uncoded(MISSING_CREDENTIALS)),
    };
    let credentials = format!("{}:{}", url_decode(username), url_decode(password));
    let token = general_purpose::STANDARD.encode(credentials.as_bytes());

    let mut path = match uri.raw_path.as_deref() {
        None | Some("") => "/".to_owned(),
        Some(path) => path.to_owned(),
    };
    if !path.ends_with('/') {
        path.push('/');
    }
    path.push_str("accounts");
    let query = start.map(|date| {
        let epoch = date
            .and_hms_opt(0, 0, 0)
            .map_or(0, |t| t.and_utc().timestamp());
        format!("version=2&start-date={epoch}")
    });
    Ok(AccountsRequest {
        url: dispatch_url(&uri, Some(&path), query.as_deref())?,
        authorization: format!("Basic {token}"),
    })
}

fn decode_token(compact: &str) -> Result<String, SyncError> {
    let stripped: String = compact
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r'))
        .collect();
    let missing = (4 - stripped.len() % 4) % 4;
    let padded = format!("{stripped}{}", "=".repeat(missing));
    let bytes = STANDARD
        .decode(&padded)
        .or_else(|_| URL_SAFE.decode(&padded))
        .map_err(|_| SyncError::uncoded(NOT_A_TOKEN))?;
    Ok(java_trim(&String::from_utf8_lossy(&bytes)).to_owned())
}

fn parse(value: &str) -> Result<JavaUri, SyncError> {
    java_uri::parse(value).map_err(|_| SyncError::uncoded(NOT_A_TOKEN))
}

fn bridge_refused() -> SyncError {
    SyncError::uncoded(format!(
        "Picsou only connects to SimpleFIN Bridge ({BRIDGE_HOST})."
    ))
}

fn assert_https(uri: &JavaUri, require_user_info: bool) -> Result<(), SyncError> {
    let https = uri
        .scheme
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("https"));
    let Some(host) = uri.host.as_deref().filter(|h| https && !java_is_blank(h)) else {
        return Err(SyncError::uncoded(
            "A SimpleFIN URL must be an https address.",
        ));
    };
    if !host.eq_ignore_ascii_case(BRIDGE_HOST) || (uri.port != -1 && uri.port != 443) {
        return Err(bridge_refused());
    }
    let has_user_info = uri.raw_user_info.as_deref().is_some_and(|u| !u.is_empty());
    if require_user_info && !has_user_info {
        return Err(SyncError::uncoded(MISSING_CREDENTIALS));
    }
    if !require_user_info && has_user_info {
        return Err(SyncError::uncoded(
            "A SimpleFIN setup token must not contain credentials.",
        ));
    }
    Ok(())
}

/// The URL the request goes to: the checked host, never the user info, and a second check on
/// what the HTTP client will actually connect to.
fn dispatch_url(uri: &JavaUri, path: Option<&str>, query: Option<&str>) -> Result<Url, SyncError> {
    let mut text = format!("https://{BRIDGE_HOST}{}", path.unwrap_or_default());
    if let Some(query) = query {
        text.push('?');
        text.push_str(query);
    }
    let url = Url::parse(&text).map_err(|_| SyncError::uncoded(NOT_A_TOKEN))?;
    let same_host = uri
        .host
        .as_deref()
        .is_some_and(|h| h.eq_ignore_ascii_case(BRIDGE_HOST));
    if !same_host
        || url.host_str() != Some(BRIDGE_HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(bridge_refused());
    }
    Ok(url)
}

/// URLDecoder.decode after a literal '+' became %2B: a plus stays a plus.
fn url_decode(value: &str) -> String {
    percent_decode_lossy(value)
}

/// The access URL's username as a hint: its last four characters, else a fixed mask.
pub fn mask(access_url: &str) -> String {
    const MASK: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";
    let Ok(uri) = java_uri::parse(access_url) else {
        return MASK.to_owned();
    };
    let Some(user_info) = uri.raw_user_info.map(|u| percent_decode_lossy(&u)) else {
        return MASK.to_owned();
    };
    if java_is_blank(&user_info) {
        return MASK.to_owned();
    }
    let username: Vec<u16> = user_info
        .split(':')
        .next()
        .unwrap_or_default()
        .encode_utf16()
        .collect();
    if username.len() <= 4 {
        return MASK.to_owned();
    }
    format!(
        "{MASK}{}",
        String::from_utf16_lossy(&username[username.len() - 4..])
    )
}
