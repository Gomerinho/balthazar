//! What the holdings, analysis and security endpoints share: the ETF composition sources (one per
//! issuer site, wired in order), the insight cache and the on-demand profile refresh.

use std::sync::Arc;

use async_trait::async_trait;

use crate::accounts::analysis::profiles::RefreshRunner;
use crate::accounts::security::{EtfComposition, InsightCache, SecurityRef};

/// EtfCompositionProvider: one issuer's look-through.
#[async_trait]
pub trait EtfCompositionProvider: Send + Sync {
    fn supports(&self, security: &SecurityRef) -> bool;
    async fn fetch(&self, security: &SecurityRef) -> Option<EtfComposition>;

    /// Fetches the breakdown of a physical reference ETF ISIN representing the index tracked by a
    /// synthetic ETF whose primary provider returned its collateral/substitution basket instead.
    async fn fetch_index_proxy(&self, _proxy_isin: &str) -> Option<EtfComposition> {
        None
    }
}

/// Every seam of the holdings, analysis and security endpoints.
#[derive(Default)]
pub struct AnalysisSeams {
    pub etf_compositions: Vec<Arc<dyn EtfCompositionProvider>>,
    /// The one on-demand refresh pass at a time.
    pub profile_runner: RefreshRunner,
    pub insights: InsightCache,
}
