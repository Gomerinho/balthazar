//! The Enable Banking sync's settings source and countries cache, held by AppState as
//! state.sync.enable_banking.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use rsa::PrivateKey;

use crate::AppState;
use crate::error::AppResult;
use crate::setup_auth::enable_banking::EnableBankingSettings;

/// EnableBankingConfigProvider: the connection settings (track T1 owns the admin settings).
#[async_trait::async_trait]
pub trait ConfigSource: Send + Sync {
    async fn application_id(&self, state: &AppState) -> AppResult<Option<String>>;
    /// The JWT kid; the application id when no key id is configured.
    async fn key_id(&self, state: &AppState) -> AppResult<Option<String>>;
    async fn redirect_uri(&self, state: &AppState) -> AppResult<Option<String>>;
    fn private_key(&self, state: &AppState) -> AppResult<Option<PrivateKey>>;
}

/// app_setting first, the ENABLEBANKING_* environment second, the key file before the inline PEM.
pub struct AppSettingConfig;

#[async_trait::async_trait]
impl ConfigSource for AppSettingConfig {
    async fn application_id(&self, state: &AppState) -> AppResult<Option<String>> {
        EnableBankingSettings::new(state).application_id().await
    }

    async fn key_id(&self, state: &AppState) -> AppResult<Option<String>> {
        EnableBankingSettings::new(state).key_id().await
    }

    async fn redirect_uri(&self, state: &AppState) -> AppResult<Option<String>> {
        EnableBankingSettings::new(state).redirect_uri().await
    }

    fn private_key(&self, state: &AppState) -> AppResult<Option<PrivateKey>> {
        EnableBankingSettings::new(state).private_key()
    }
}

pub struct Hooks {
    pub config: Arc<dyn ConfigSource>,
    /// The connector's countries cache: the last non-empty list and when it was fetched.
    pub(super) countries: Mutex<Option<(Vec<String>, DateTime<Utc>)>>,
}

impl Hooks {
    pub fn new() -> Self {
        Self {
            config: Arc::new(AppSettingConfig),
            countries: Mutex::new(None),
        }
    }
}

impl Default for Hooks {
    fn default() -> Self {
        Self::new()
    }
}
