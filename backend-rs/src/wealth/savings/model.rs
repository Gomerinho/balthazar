//! SavingsProduct, RateBasis, RegulatedRates and SavingsInterestConfigRepository.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::db::{DbExec, DbFromRow};
use crate::ledger::model::AccountType;

crate::db::string_enum!(SavingsProduct {
    LivretA = "LIVRET_A",
    Ldds = "LDDS",
    Lep = "LEP",
    Commercial = "COMMERCIAL",
});

impl SavingsProduct {
    pub fn is_regulated(self) -> bool {
        self != Self::Commercial
    }
}

crate::db::string_enum!(RateBasis {
    Gross = "GROSS",
    Net = "NET",
});

/// The official rates and ceilings of the regulated books (service-public.fr, 2025-02 and 2026).
pub struct RegulatedRates;

impl RegulatedRates {
    pub const LIVRET_A: &str = "2.40";
    pub const LDDS: &str = "2.40";
    pub const LEP: &str = "3.50";
    pub const LIVRET_A_CEILING: &str = "22950.00";
    pub const LDDS_CEILING: &str = "12000.00";
    pub const LEP_CEILING: &str = "10000.00";
}

/// One savings_interest_config row, without its audit columns.
#[derive(Debug, Clone, PartialEq, DbFromRow)]
pub struct SavingsConfig {
    pub account_id: i64,
    pub product: SavingsProduct,
    pub annual_rate: Decimal,
    pub rate_basis: RateBasis,
    pub tax_rate_pct: Option<Decimal>,
    pub ceiling: Option<Decimal>,
}

pub async fn find_by_account(
    db: impl DbExec<'_>,
    account_id: i64,
) -> crate::db::Result<Option<SavingsConfig>> {
    // The callers check the account first.
    crate::db::query_as::<SavingsConfig>(crate::db::sql_any_member!(
        "SELECT account_id, product, annual_rate, rate_basis, tax_rate_pct, ceiling \
         FROM savings_interest_config WHERE account_id = ?1"
    ))
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// The account ids among ids that have a config.
pub async fn configured_accounts(db: impl DbExec<'_>, ids: &[i64]) -> crate::db::Result<Vec<i64>> {
    // The callers check the account first.
    crate::db::query_scalar::<i64>(crate::db::sql_any_member!(
        "SELECT account_id FROM savings_interest_config WHERE account_id IN (SELECT value FROM json_each(?1))"
    ))
    .bind(ids)
    .fetch_all(db)
    .await
}

pub async fn upsert(
    db: impl DbExec<'_>,
    config: &SavingsConfig,
    at: DateTime<Utc>,
) -> crate::db::Result<()> {
    crate::db::query(
        // The callers check the account first.
        crate::db::sql_any_member!("INSERT INTO savings_interest_config (account_id, product, annual_rate, rate_basis, tax_rate_pct, ceiling, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7) \
         ON CONFLICT (account_id) DO UPDATE SET product = EXCLUDED.product, annual_rate = EXCLUDED.annual_rate, \
         rate_basis = EXCLUDED.rate_basis, tax_rate_pct = EXCLUDED.tax_rate_pct, ceiling = EXCLUDED.ceiling, \
         updated_at = EXCLUDED.updated_at"),
    )
    .bind(config.account_id)
    .bind(config.product)
    .bind(config.annual_rate)
    .bind(config.rate_basis)
    .bind(config.tax_rate_pct)
    .bind(config.ceiling)
    .bind(at)
    .execute(db)
    .await
    .map(drop)
}

/// insertIfAbsent: a concurrent or earlier configuration wins without raising. True when a
/// row was created.
pub async fn insert_if_absent(
    db: impl DbExec<'_>,
    config: &SavingsConfig,
) -> crate::db::Result<bool> {
    let result = crate::db::query(
        // The callers check the account first.
        crate::db::sql_any_member!("INSERT INTO savings_interest_config (account_id, product, annual_rate, rate_basis, ceiling) \
         VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (account_id) DO NOTHING"),
    )
    .bind(config.account_id)
    .bind(config.product)
    .bind(config.annual_rate)
    .bind(config.rate_basis)
    .bind(config.ceiling)
    .execute(db)
    .await?;
    Ok(result > 0)
}

/// SavingsAutoConfigService.configureIfMissing: the legal product, rate (net) and ceiling of a Livret A,
/// LDDS or LEP a bank sync imported; every other type stays manual. A configuration the user saved is
/// never overwritten. True when one was created.
pub async fn configure_if_missing(
    db: impl DbExec<'_>,
    account_id: i64,
    account_type: AccountType,
) -> crate::db::Result<bool> {
    let (product, rate, ceiling) = match account_type {
        AccountType::LivretA => (
            SavingsProduct::LivretA,
            RegulatedRates::LIVRET_A,
            RegulatedRates::LIVRET_A_CEILING,
        ),
        AccountType::Ldds => (
            SavingsProduct::Ldds,
            RegulatedRates::LDDS,
            RegulatedRates::LDDS_CEILING,
        ),
        AccountType::Lep => (
            SavingsProduct::Lep,
            RegulatedRates::LEP,
            RegulatedRates::LEP_CEILING,
        ),
        _ => return Ok(false),
    };
    insert_if_absent(
        db,
        &SavingsConfig {
            account_id,
            product,
            annual_rate: rate.parse().expect("regulated rate literal"),
            rate_basis: RateBasis::Net,
            tax_rate_pct: None,
            ceiling: Some(ceiling.parse().expect("regulated ceiling literal")),
        },
    )
    .await
}

pub async fn delete_by_account(db: impl DbExec<'_>, account_id: i64) -> crate::db::Result<()> {
    // The callers check the account first.
    crate::db::query(crate::db::sql_any_member!(
        "DELETE FROM savings_interest_config WHERE account_id = ?1"
    ))
    .bind(account_id)
    .execute(db)
    .await
    .map(drop)
}
