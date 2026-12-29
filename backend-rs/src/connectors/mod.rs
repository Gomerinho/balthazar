//! The bank sidecar controllers and the generic sidecar client (track T6). `registry` says what
//! each bank does; `sidecar` holds what they share.

pub mod amex;
pub mod amundi;
pub mod banque_populaire;
pub mod bnp;
pub mod bourse_direct;
pub mod bourso;
pub mod bpce;
pub mod bricks;
pub mod caisse_epargne;
pub mod cic;
pub mod cmes;
pub mod corum;
pub mod degiro;
pub mod fortuneo;
pub mod lbp;
pub mod linxea;
pub mod natixis;
pub mod premiere_brique;
pub mod registry;
pub mod revolut;
pub mod seams;
pub mod sidecar;
pub mod sofidy;
pub mod trade_republic;

use std::collections::HashMap;

use self::seams::Seams;
use self::sidecar::jobs::Jobs;
use self::sidecar::pending::PendingLogins;
use self::sidecar::removals::Removals;
use crate::AppState;
use crate::config::Config;
use crate::http::routes::Routes;
use crate::ledger::sidecar::SidecarBank;
use crate::native_sidecars::NativeSidecars;

pub fn register(routes: &mut Routes) {
    for &bank in SidecarBank::ALL {
        (registry::connector(bank).routes)(routes);
    }
}

/// The connectors' shared state, held by AppState as state.connectors.
pub struct Connectors {
    bases: HashMap<&'static str, String>,
    api_key: Option<String>,
    sidecar_http: reqwest::Client,
    pub jobs: Jobs,
    pub seams: Seams,
    /// The connections members removed, for the banks that keep no record of their own.
    pub removals: Removals,
    /// CMES and CIC logins waiting for their second factor.
    pub cmes_logins: PendingLogins,
    pub cic_logins: PendingLogins,
    /// Natixis logins waiting for their code (no credentials are kept).
    pub natixis_logins: PendingLogins,
    /// Trade Republic's WebSocket endpoint and the login generations a disconnect bumps.
    pub trade_republic: trade_republic::Runtime,
    /// Native in-process sidecar implementations (dispatched when a bank URL is `native://...`).
    pub native: NativeSidecars,
}

impl Connectors {
    /// Validates every sidecar URL, so a deployment that would send credentials in cleartext over
    /// a network never starts.
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        check_registry(config)?;
        let mut bases = HashMap::new();
        for (service, url) in &config.sidecars {
            let name = SidecarBank::ALL
                .iter()
                .find(|bank| bank.service_name() == *service)
                .map_or("connector", |bank| bank.label());
            let base = sidecar::base_url::validate(name, url).map_err(anyhow::Error::msg)?;
            bases.insert(*service, base);
        }
        Ok(Self {
            bases,
            api_key: config.sidecar_api_key.clone(),
            // Only the configured endpoint may receive the sidecar key and request body.
            // Reuse a dedicated pool so provider calls keep their own redirect policy.
            sidecar_http: crate::http::http_client_builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            jobs: Jobs::default(),
            seams: Seams::default(),
            removals: Removals::default(),
            cmes_logins: PendingLogins::default(),
            cic_logins: PendingLogins::default(),
            natixis_logins: PendingLogins::default(),
            trade_republic: trade_republic::Runtime::default(),
            native: NativeSidecars::from_config(config),
        })
    }

    /// The validated base URL of a sidecar by its compose service name.
    pub fn base_url(&self, service: &str) -> &str {
        self.bases.get(service).map_or("", String::as_str)
    }

    /// APP_SIDECAR_API_KEY, trimmed; None when blank, so no empty header is ever sent.
    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

/// What the compiler cannot check of a connector: the start stops instead.
fn check_registry(config: &Config) -> anyhow::Result<()> {
    for &bank in SidecarBank::ALL {
        anyhow::ensure!(
            config.sidecars.contains_key(bank.service_name()),
            "{bank}: no URL for {}, which sidecars.tsv or config.rs must give",
            bank.service_name()
        );
        anyhow::ensure!(
            registry::connector(bank).removal.is_some() == bank.spec().connection.is_some(),
            "{bank}: its spec names a connection and the registry cannot remove it, or the reverse"
        );
    }
    Ok(())
}

/// Every persisted QUEUED or RUNNING session becomes a retryable failure, run at startup. A
/// recovery that fails aborts startup, since that session would block every later sync of its
/// bank.
pub async fn recover_interrupted_syncs(state: &AppState) -> anyhow::Result<()> {
    for &bank in SidecarBank::ALL {
        let Some(recover) = registry::connector(bank).recover else {
            continue;
        };
        recover(state)
            .await
            .map_err(|e| recovery_failed(&bank.source().replace('-', "_"), e))?;
    }
    Ok(())
}

fn recovery_failed(bank: &str, error: crate::db::Error) -> anyhow::Error {
    tracing::error!("{bank} sync recovery failed; aborting application startup: {error}");
    anyhow::anyhow!("{bank} sync recovery failed: {error}")
}
