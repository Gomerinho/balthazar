//! What the connectors need from a module they cannot name, and the Revolut discovery progress.

use std::sync::Arc;

use async_trait::async_trait;

/// BankLogoResolver.logoUrlOrNull (the Enable Banking catalog): an institution's logo by its name. A trait
/// because `sync`, which holds the catalog, already names `connectors`: a direct call back would be a cycle.
#[async_trait]
pub trait BankLogos: Send + Sync {
    /// None when the catalog is not configured, unreachable or has no match.
    async fn logo_url(&self, country: &str, institution_name: &str) -> Option<String>;
}

/// Enable Banking not configured: no logo.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoBankLogos;

#[async_trait]
impl BankLogos for NoBankLogos {
    async fn logo_url(&self, _country: &str, _institution_name: &str) -> Option<String> {
        None
    }
}

/// The connectors' plug-in points, held by state.connectors.seams.
pub struct Seams {
    pub bank_logos: Arc<dyn BankLogos>,
    /// SyncProgressService of the Revolut discovery (RevolutController).
    pub revolut_progress: Arc<crate::connectors::revolut::RevolutProgress>,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            bank_logos: Arc::new(NoBankLogos),
            revolut_progress: Arc::default(),
        }
    }
}
