//! The app_setting key/value rows the setup wizard writes and the security chain reads.

use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};

use crate::AppState;
use crate::db::DbExec;

pub const SETUP_STATE: &str = "setup.state";
pub const CORS_ALLOWED_ORIGINS: &str = "cors.allowed-origins";
pub const SECURE_COOKIES: &str = "app.secure-cookies";
pub const ENABLEBANKING_APP_ID: &str = "enablebanking.application-id";
pub const ENABLEBANKING_KEY_ID: &str = "enablebanking.key-id";
pub const ENABLEBANKING_REDIRECT_URI: &str = "enablebanking.redirect-uri";
pub const BOURSO_AUTH_URL: &str = "bourso-auth.url";

pub async fn read(state: &AppState, key: &str) -> Result<Option<String>, crate::db::Error> {
    read_with(&state.db, key).await
}

pub async fn read_with<'e>(
    db: impl DbExec<'e>,
    key: &str,
) -> Result<Option<String>, crate::db::Error> {
    crate::db::query_scalar(crate::db::sql!(
        "SELECT value FROM app_setting WHERE setting_key = ?1"
    ))
    .bind(key)
    .fetch_optional(db)
    .await
}

pub async fn read_many<'e>(
    db: impl DbExec<'e>,
    keys: &[String],
) -> Result<HashMap<String, String>, crate::db::Error> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(String, String)> = crate::db::query_as(crate::db::sql!(
        "SELECT setting_key, value FROM app_setting WHERE setting_key IN (SELECT value FROM json_each(?1))"
    ))
    .bind(keys)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn upsert<'e>(
    db: impl DbExec<'e>,
    key: &str,
    value: &str,
    at: DateTime<Utc>,
) -> Result<(), crate::db::Error> {
    crate::db::query(
        crate::db::sql!("INSERT INTO app_setting (setting_key, value, created_at, updated_at) VALUES (?1, ?2, ?3, ?3) \
         ON CONFLICT (setting_key) DO UPDATE SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at"),
    )
    .bind(key)
    .bind(value)
    .bind(at)
    .execute(db)
    .await?;
    Ok(())
}

/// Boolean.parseBoolean: true only for "true", ignoring case.
pub fn parse_bool(value: &str) -> bool {
    value.eq_ignore_ascii_case("true")
}

/// The stored values of the two settings the middleware reads on every request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecurityValues {
    pub cors_allowed_origins: Option<String>,
    pub secure_cookies: Option<String>,
}

/// An in-process copy of [`SecurityValues`], so the CORS and cookie middleware do not query
/// `app_setting` on every request. Only [`upsert_security`] writes those keys while the app
/// runs (a backup import runs offline), and it invalidates the copy. The generation stops a
/// read that started before a write from storing the old values after it.
#[derive(Default)]
pub struct SecurityCache {
    generation: AtomicU64,
    values: RwLock<Option<SecurityValues>>,
}

impl SecurityCache {
    fn get(&self) -> Option<SecurityValues> {
        self.values
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Keeps `values` unless a write invalidated the cache after `generation` was read.
    fn store_if_current(&self, generation: u64, values: SecurityValues) {
        let mut slot = self
            .values
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.generation.load(Ordering::Acquire) == generation {
            *slot = Some(values);
        }
    }

    pub fn invalidate(&self) {
        let mut slot = self
            .values
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.generation.fetch_add(1, Ordering::AcqRel);
        *slot = None;
    }
}

/// The stored security settings, from the cache or the database. None when the database
/// cannot be read: the callers then fall back to the configuration, as before the cache.
pub async fn security_values(state: &AppState) -> Option<SecurityValues> {
    let cache = &state.security_settings;
    if let Some(values) = cache.get() {
        return Some(values);
    }
    let generation = cache.generation();
    let values = SecurityValues {
        cors_allowed_origins: read(state, CORS_ALLOWED_ORIGINS).await.ok()?,
        secure_cookies: read(state, SECURE_COOKIES).await.ok()?,
    };
    cache.store_if_current(generation, values.clone());
    Some(values)
}

/// Writes one of the cached security keys and invalidates the copy, even when the write fails
/// (it may have committed before the error).
pub async fn upsert_security(
    state: &AppState,
    key: &str,
    value: &str,
) -> Result<(), crate::db::Error> {
    debug_assert!(key == CORS_ALLOWED_ORIGINS || key == SECURE_COOKIES);
    let written = upsert(&state.db, key, value, state.clock.now()).await;
    state.security_settings.invalidate();
    written
}

/// SecureCookieProvider: the wizard's choice, else SECURE_COOKIES.
pub async fn secure_cookies(state: &AppState) -> bool {
    match security_values(state).await.and_then(|v| v.secure_cookies) {
        Some(value) => parse_bool(&value),
        None => state.config.secure_cookies,
    }
}

/// The API origin policy (DynamicCorsConfigurationSource): the setup wizard's origins, else
/// ALLOWED_ORIGINS; wildcard entries are dropped. None means no cross-origin access.
pub async fn cors_origins(state: &AppState) -> Option<Vec<String>> {
    let parse = |csv: &str| -> Vec<String> {
        csv.split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty() && !o.contains('*'))
            .map(str::to_owned)
            .collect()
    };
    let stored = security_values(state)
        .await
        .and_then(|v| v.cors_allowed_origins)
        .map(|v| parse(&v))
        .filter(|l| !l.is_empty());
    let origins = stored.unwrap_or_else(|| parse(&state.config.cors_allowed_origins));
    (!origins.is_empty()).then_some(origins)
}
