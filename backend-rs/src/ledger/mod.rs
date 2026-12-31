//! The ledger shared by every domain: accounts, holdings, transactions, balance
//! snapshots, FX reads, ownership shares and the ingestion primitives.
//! It serves no endpoint; see README.md beside this file for the API the other modules use.

pub mod access;
pub mod accounts;
pub mod bank_import;
pub mod cash_history;
pub mod categorize;
pub mod decimal;
pub mod display_name;
pub mod display_prefs;
pub mod holding_compute;
pub mod holding_dedup;
pub mod holdings;
pub mod instrument;
pub mod liabilities;
pub mod loans;
pub mod manual_ledger;
pub mod manual_transactions;
pub mod members;
pub mod merchants;
pub mod model;
pub mod paypal;
pub mod peer_loans;
pub mod price_alias;
pub mod price_basis;
pub mod prices;
pub mod providers;
pub mod purchase_history;
pub mod reconstruct;
pub mod sidecar;
pub mod sidecar_import;
pub mod snapshots;
pub mod sync_error;
pub mod sync_values;
pub mod transactions;
pub mod transfers;
pub mod valuation;

use std::sync::Arc;

use crate::clock::AppClock;
use crate::db::Db;
use tokio::sync::OnceCell;

use self::merchants::KnowledgeBase;
use self::prices::{PriceRead, RecordedPrices};
use self::reconstruct::Reconstructor;
use self::transfers::{DividendClassifier, NoDividendClassifier};

/// The ledger's plug-in points, held by the application as state.ledger. Each starts with the
/// behavior Java has when the provider is absent; `AppState::new` puts in the one of the module
/// above, which `ledger` cannot name.
pub struct Ledger {
    /// `market`'s provider-backed price service: a ticker without a fresh price is asked of the
    /// providers and waited for. What gets stored is read through this one.
    pub prices: Arc<dyn PriceRead>,
    /// The screens' reader: the last known price at once, the live one fetched behind the
    /// answer. Only inside a screen's GET: elsewhere it reads as `prices` does. For figures that
    /// are only shown, never stored.
    pub screen_prices: Arc<dyn PriceRead>,
    /// `wealth`'s DividendReceiptService.classifyRecent.
    pub dividends: Arc<dyn DividendClassifier>,
    knowledge_base: OnceCell<Arc<KnowledgeBase>>,
}

impl Ledger {
    pub fn new(db: Db) -> Self {
        Self {
            prices: Arc::new(RecordedPrices::new(db.clone())),
            screen_prices: Arc::new(RecordedPrices::new(db)),
            dividends: Arc::new(NoDividendClassifier),
            knowledge_base: OnceCell::new(),
        }
    }

    /// The history rebuilds, with the price service plugged in here.
    pub fn reconstructor<'a>(&'a self, db: &'a Db, clock: &'a AppClock) -> Reconstructor<'a> {
        Reconstructor {
            db,
            clock,
            prices: &*self.prices,
        }
    }

    /// The merchant knowledge base, loaded once (MerchantKnowledgeBase's @PostConstruct).
    pub async fn knowledge_base(&self, db: &Db) -> crate::db::Result<Arc<KnowledgeBase>> {
        self.knowledge_base
            .get_or_try_init(|| async { KnowledgeBase::load(db).await.map(Arc::new) })
            .await
            .cloned()
    }

    /// Same as [`knowledge_base`], reusing an already-open connection/transaction handle.
    pub async fn knowledge_base_on(
        &self,
        conn: &mut crate::db::DbHandle<'_>,
    ) -> crate::db::Result<Arc<KnowledgeBase>> {
        self.knowledge_base
            .get_or_try_init(|| async { KnowledgeBase::load_on(conn).await.map(Arc::new) })
            .await
            .cloned()
    }
}
