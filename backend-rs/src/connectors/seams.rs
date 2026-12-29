//! The narrow calls the connectors make into services other tracks own. Each default is what
//! Java does when that side has nothing; the coordinator swaps in the real implementation.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;

use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::model::{Account, AccountType, CardNature};
use crate::ledger::valuation;

/// AccountService.toResponse (track T2): the AccountResponse a sync endpoint answers with.
#[async_trait]
pub trait AccountResponses: Send + Sync {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value>;
}

/// The AccountResponse fields the account row alone decides (no real-estate, debt, savings, SCPI,
/// contract, institution or display-preference overlays, which track T2 owns).
#[derive(Debug, Default, Clone, Copy)]
pub struct AccountRowResponses;

#[serde_with::skip_serializing_none]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountRow<'a> {
    id: i64,
    name: &'a str,
    #[serde(rename = "type")]
    account_type: AccountType,
    provider: Option<&'a str>,
    currency: &'a str,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    current_balance: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    current_balance_eur: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    cash_balance: Option<Decimal>,
    last_synced_at: Option<DateTime<Utc>>,
    is_manual: bool,
    color: &'a str,
    ticker: Option<&'a str>,
    logo_url: Option<&'a str>,
    logo_key: Option<&'a str>,
    created_at: DateTime<Utc>,
    opened_at: Option<NaiveDate>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    payment_due_amount: Option<Decimal>,
    payment_due_date: Option<NaiveDate>,
    reward_points: Option<i64>,
    parent_account_id: Option<i64>,
    hidden: bool,
    list_collapsed: bool,
    card_nature: Option<CardNature>,
}

#[async_trait]
impl AccountResponses for AccountRowResponses {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        let eur = valuation::signed_live_balance_eur(
            &mut conn,
            &*state.ledger.prices,
            account,
            state.clock.today(),
        )
        .await?;
        let row = AccountRow {
            id: account.id,
            name: &account.name,
            account_type: account.account_type,
            provider: account.provider.as_deref(),
            currency: &account.currency,
            current_balance: account.current_balance,
            current_balance_eur: eur,
            cash_balance: account.cash_balance,
            last_synced_at: account.last_synced_at,
            is_manual: account.is_manual,
            color: &account.color,
            ticker: account.ticker.as_deref(),
            logo_url: account.logo_url.as_deref(),
            logo_key: account.logo_key.as_deref(),
            created_at: account.created_at,
            opened_at: account.opened_at,
            payment_due_amount: account.payment_due_amount,
            payment_due_date: account.payment_due_date,
            reward_points: account.reward_points,
            parent_account_id: account.parent_account_id,
            hidden: account.hidden,
            list_collapsed: false,
            card_nature: account.card_nature,
        };
        serde_json::to_value(row).map_err(AppError::internal)
    }
}

/// BankLogoResolver.logoUrlOrNull (Enable Banking catalog, track T5): an institution's logo by its name.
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

/// ScpiProvider (track T4): a client space whose funds a sync maps onto SCPI accounts, stored by
/// name in scpi_provider_fund. Louve Invest is left out: no connector of this track syncs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScpiProvider {
    Corum,
    Sofidy,
}

impl ScpiProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Corum => "CORUM",
            Self::Sofidy => "SOFIDY",
        }
    }

    /// What a synced account shows as its provider and management company.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Corum => "CORUM",
            Self::Sofidy => "Sofidy",
        }
    }
}

/// ScpiFundOutcome (track T4): what the latest sync did with one provider fund.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScpiFundOutcome {
    Created,
    Linked,
    Updated,
    PriceIncomplete,
    Ambiguous,
    Ignored,
    MissingAtProvider,
}

impl ScpiFundOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Linked => "LINKED",
            Self::Updated => "UPDATED",
            Self::PriceIncomplete => "PRICE_INCOMPLETE",
            Self::Ambiguous => "AMBIGUOUS",
            Self::Ignored => "IGNORED",
            Self::MissingAtProvider => "MISSING_AT_PROVIDER",
        }
    }
}

impl fmt::Display for ScpiFundOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// ScpiFundReconciler.SyncedFund without the fields only Louve Invest publishes. A None
/// subscription price leaves the stored one alone; a None withdrawal price keeps the balance.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncedFund {
    pub fund_code: String,
    pub label: Option<String>,
    pub quantity: Decimal,
    pub subscription_price: Option<Decimal>,
    pub withdrawal_price: Option<Decimal>,
}

/// ScpiFundReconciler and ScpiPositionService.applySyncedPosition (track T4), as the CORUM and
/// Sofidy syncs call them: in the sync's own transaction.
#[async_trait]
pub trait ScpiFunds: Send + Sync {
    /// reconcile: the outcome per fund code, in snapshot order, then the funds no longer listed.
    async fn reconcile(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ScpiProvider,
        funds: &[SyncedFund],
        synced_at: DateTime<Utc>,
    ) -> AppResult<Vec<(String, ScpiFundOutcome)>>;

    /// SofidySyncService.reconcileSoldFunds: every position linked to a fund of `provider` that
    /// `listed` lacks is closed at zero shares, its account kept; how many were closed.
    async fn close_unlisted(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ScpiProvider,
        listed: &HashSet<String>,
        now: DateTime<Utc>,
    ) -> AppResult<usize>;
}

/// SavingsAutoConfigService.configureIfMissing (savings track, track T4): the default interest
/// configuration of a regulated livret a bank sync imported, written in the sync's transaction.
#[async_trait]
pub trait SavingsAutoConfig: Send + Sync {
    /// Whether a configuration was created; one the user saved is never overwritten.
    async fn configure_if_missing(
        &self,
        conn: &mut DbHandle<'_>,
        account_id: i64,
        account_type: AccountType,
    ) -> crate::db::Result<bool>;
}

/// SavingsAutoConfigService itself: the legal product, rate (RegulatedRates, NET) and ceiling of
/// a Livret A, LDDS or LEP; every other type stays manual.
#[derive(Debug, Default, Clone, Copy)]
pub struct RegulatedSavingsDefaults;

#[async_trait]
impl SavingsAutoConfig for RegulatedSavingsDefaults {
    async fn configure_if_missing(
        &self,
        conn: &mut DbHandle<'_>,
        account_id: i64,
        account_type: AccountType,
    ) -> crate::db::Result<bool> {
        let (product, rate, ceiling) = match account_type {
            AccountType::LivretA => ("LIVRET_A", "2.40", "22950.00"),
            AccountType::Ldds => ("LDDS", "2.40", "12000.00"),
            AccountType::Lep => ("LEP", "3.50", "10000.00"),
            _ => return Ok(false),
        };
        let decimal = |v: &str| v.parse::<Decimal>().expect("regulated rate literal");
        // ON CONFLICT, not insert-and-catch: a violation would abort the sync's transaction.
        let inserted = crate::db::query(
            crate::db::sql!("INSERT INTO savings_interest_config (account_id, product, annual_rate, rate_basis, ceiling) \
             VALUES (?1, ?2, ?3, 'NET', ?4) \
             ON CONFLICT (account_id) DO NOTHING"),
        )
        .bind(account_id)
        .bind(product)
        .bind(decimal(rate))
        .bind(decimal(ceiling))
        .execute(conn)
        .await?;
        Ok(inserted > 0)
    }
}

/// The connectors' plug-in points, held by state.connectors.seams.
pub struct Seams {
    pub accounts: Arc<dyn AccountResponses>,
    pub bank_logos: Arc<dyn BankLogos>,
    pub scpi_funds: Arc<dyn ScpiFunds>,
    /// SyncProgressService of the Revolut discovery (RevolutController).
    pub revolut_progress: Arc<crate::connectors::revolut::RevolutProgress>,
    pub savings: Arc<dyn SavingsAutoConfig>,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            accounts: Arc::new(AccountRowResponses),
            bank_logos: Arc::new(NoBankLogos),
            scpi_funds: Arc::new(super::corum::scpi_funds::RecordedScpiFunds),
            revolut_progress: Arc::default(),
            savings: Arc::new(RegulatedSavingsDefaults),
        }
    }
}
