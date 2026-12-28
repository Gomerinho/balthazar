//! Turns the Linxea contracts API answers into the `/portfolio` contract payload.
//!
//! Pure functions, no network: `mod.rs` reads the pages and hands them over. Every amount is a
//! JSON number upstream; a string, a negative value, a missing field or lines that do not add up
//! to the contract's balance mean the format moved, and the whole portfolio is refused rather than
//! half-written. Arithmetic on upstream numbers is checked: a parser of external data never panics.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;
use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::ledger::decimal::HALF_UP;
use crate::ledger::sync_values::lines_close;

pub const FORMAT_CHANGED: &str = "UPSTREAM_FORMAT_CHANGED";
pub const PORTFOLIO_INCOMPLETE: &str = "PORTFOLIO_INCOMPLETE";

/// The ids Picsou puts in an API path: the same shape `mod.rs` allows there.
pub(crate) static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[0-9A-Za-z-]{1,40}\z").expect("valid id regex"));
static ISIN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Z]{2}[A-Z0-9]{9}[0-9]\z").expect("valid ISIN regex"));
// A security or operation code; never `.` or `..`.
static CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9_.-]{0,39}\z").expect("valid code regex"));
const MAX_LABEL_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioError {
    pub code: &'static str,
    pub message: String,
}

impl PortfolioError {
    fn format(message: impl Into<String>) -> Self {
        Self {
            code: FORMAT_CHANGED,
            message: message.into(),
        }
    }
}

type Result<T> = std::result::Result<T, PortfolioError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingPayload {
    pub code: String,
    pub isin: Option<String>,
    pub label: String,
    /// Linxea's category (`STOCK`, `DIVERSIFIED`, `REAL_ESTATE`, `FONDS_EURO`, ...).
    pub asset_class: Option<String>,
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub value_eur: Decimal,
    pub euro_fund: bool,
    pub nav_date: Option<String>,
    pub average_purchase_price: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecurringPayload {
    pub amount_eur: Decimal,
    pub frequency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalancePoint {
    pub date: String,
    pub balance_eur: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationPayload {
    pub external_id: String,
    pub date: String,
    /// Signed: a payment is positive, a fee negative.
    pub amount_eur: Decimal,
    /// Linxea's category (`PAYMENTS`, `SCHEDULED_PAYMENTS`, `FEES`, `DIVIDENDS`, ...).
    pub category: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractPayload {
    pub external_id: String,
    pub product: String,
    pub name: String,
    pub insurer: Option<String>,
    /// `ASSURANCE_VIE` or `PER`: Linxea files both as `SavingInsurance`.
    pub kind: &'static str,
    pub balance_eur: Decimal,
    pub valuation_date: Option<String>,
    /// The raw allocation lines the holdings were reconciled from, before pockets were merged:
    /// the backend repeats `lines_close` with it, as for CORUM Life.
    pub valuation_line_count: usize,
    pub paid_in_eur: Option<Decimal>,
    pub withdrawn_eur: Option<Decimal>,
    pub gain_eur: Option<Decimal>,
    pub opened_on: Option<String>,
    pub recurring: Option<RecurringPayload>,
    pub holdings: Vec<HoldingPayload>,
    pub balance_history: Vec<BalancePoint>,
    /// `None` when the list could not be read: the backend then keeps the stored rows.
    pub operations: Option<Vec<OperationPayload>>,
}

/// One contract as listed, before its lines are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedContract {
    pub id: String,
    pub kind: &'static str,
    item: Value,
}

/// The savings contracts of the list worth reading. A contract that is not active or not a
/// savings insurance (anything Picsou would not know how to value) is left out; a list whose
/// entries lack the fields that say so is refused, never read as empty.
pub fn listed_contracts(items: &[Value]) -> Result<Vec<ListedContract>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let id = str_field(item, "contractId")?;
        if !ID_RE.is_match(&id) || !seen.insert(id.clone()) {
            return Err(PortfolioError::format("contract id malformed or repeated"));
        }
        let active = item
            .get("isActive")
            .and_then(Value::as_bool)
            .ok_or_else(|| PortfolioError::format("isActive is missing"))?;
        let contract_type = str_field(object(item, "detail")?, "contractTypeCode")?;
        if !active || contract_type != "SavingInsurance" {
            tracing::info!("Linxea contract skipped: not an active savings insurance");
            continue;
        }
        let product = str_field(item, "productKey")?;
        // Linxea Spirit PER is a SavingInsurance too; the product key is what tells them apart.
        let kind = if product.ends_with("PER") {
            "PER"
        } else {
            "ASSURANCE_VIE"
        };
        out.push(ListedContract {
            id,
            kind,
            item: item.clone(),
        });
    }
    Ok(out)
}

/// What `securities/informations` says about one support.
struct Security {
    name: Option<String>,
    category: Option<String>,
    euro_fund: bool,
}

fn securities_by_code(securities: &[Value]) -> Result<HashMap<String, Security>> {
    securities
        .iter()
        .map(|s| {
            let code = str_field(s, "securityCode")?;
            let details = object(s, "securityDetails")?;
            let text = |key: &str| {
                details
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
            };
            let category = text("categoryCode");
            let euro_fund = category.as_deref() == Some("FONDS_EURO")
                || text("typeCode").as_deref() == Some("FONDS_EURO");
            let name = text("name").map(|n| n.chars().take(MAX_LABEL_CHARS).collect());
            Ok((
                code,
                Security {
                    name,
                    category,
                    euro_fund,
                },
            ))
        })
        .collect()
}

/// Builds one contract from its list entry and the pages read for it.
pub fn build_contract(
    listed: &ListedContract,
    allocations: &[Value],
    securities: &[Value],
    balance_entries: &[Value],
    operations: Option<&[Value]>,
) -> Result<ContractPayload> {
    let item = &listed.item;
    let detail = object(item, "detail")?;
    let balance = money(detail, "balanceAmount")?;
    let securities = securities_by_code(securities)?;

    let mut holdings: Vec<HoldingPayload> = Vec::with_capacity(allocations.len());
    let mut by_code: HashMap<String, usize> = HashMap::new();
    for line in allocations {
        let holding = holding(line, &securities)?;
        match by_code.get(&holding.code) {
            Some(&index) => merge(&mut holdings[index], holding)?,
            None => {
                by_code.insert(holding.code.clone(), holdings.len());
                holdings.push(holding);
            }
        }
    }

    let total = holdings
        .iter()
        .try_fold(Decimal::ZERO, |sum, h| sum.checked_add(h.value_eur))
        .ok_or_else(|| PortfolioError::format("holdings total overflows"))?;
    let lines = i32::try_from(allocations.len()).unwrap_or(i32::MAX);
    if !lines_close(total, balance, lines) {
        return Err(PortfolioError {
            code: PORTFOLIO_INCOMPLETE,
            message: format!(
                "{} lines do not add up to the contract balance",
                allocations.len()
            ),
        });
    }

    // One point per day: the latest valuation of the day wins, whatever order Linxea lists them.
    let mut by_day: BTreeMap<String, (BalanceStamp, Decimal)> = BTreeMap::new();
    for entry in balance_entries {
        let (day, stamp) = balance_date(entry, "balanceDate")?;
        let amount = money(entry, "balanceAmount")?;
        if by_day.get(&day).is_none_or(|(kept, _)| stamp >= *kept) {
            by_day.insert(day, (stamp, amount));
        }
    }
    let balance_history = by_day
        .into_iter()
        .map(|(date, (_, balance_eur))| BalancePoint { date, balance_eur })
        .collect();

    // The operations are optional: a list Picsou cannot take is dropped whole, never the valuation.
    let operations = operations.and_then(|items| match parse_operations(items) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            tracing::warn!("Linxea operations not imported code={}", err.code);
            None
        }
    });

    let recurring = match detail.get("recurringInvestmentProperty") {
        Some(Value::Object(r)) => {
            let amount = opt_money(r, "amount")?;
            let frequency = r
                .get("frequencyCode")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|f| !f.is_empty());
            match (amount, frequency) {
                (Some(amount_eur), Some(f)) if !amount_eur.is_zero() => Some(RecurringPayload {
                    amount_eur,
                    frequency: f.to_owned(),
                }),
                _ => None,
            }
        }
        _ => None,
    };

    Ok(ContractPayload {
        external_id: listed.id.clone(),
        product: str_field(item, "productKey")?,
        name: item
            .get("productName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || "Linxea".to_owned(),
                |s| s.chars().take(MAX_LABEL_CHARS).collect(),
            ),
        insurer: item
            .get("productProviderKey")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        kind: listed.kind,
        balance_eur: balance,
        valuation_date: date_field(detail, "balanceDate")?,
        valuation_line_count: allocations.len(),
        paid_in_eur: opt_money(detail, "totalInvestmentAmount")?,
        withdrawn_eur: opt_money(detail, "totalWithdrawalAmount")?,
        gain_eur: opt_signed(detail, "lossGainAmount")?,
        opened_on: date_field(item, "effectiveDate")?,
        recurring,
        holdings,
        balance_history,
        operations,
    })
}

fn holding(line: &Value, securities: &HashMap<String, Security>) -> Result<HoldingPayload> {
    let code = str_field(line, "securityCode")?;
    if !CODE_RE.is_match(&code) {
        return Err(PortfolioError::format(
            "security code has an unexpected shape",
        ));
    }
    let value_eur = money(line, "totalAmount")?;
    // A support Linxea does not describe keeps its code as label and no category.
    let security = securities.get(&code);
    let euro_fund = security.is_some_and(|s| s.euro_fund);
    let label = security
        .and_then(|s| s.name.clone())
        .unwrap_or_else(|| code.clone());
    let (quantity, unit_price, nav_date, average_purchase_price) = if euro_fund {
        // The euro fund's units carry no proven meaning (their product is not the amount): it is
        // written as euros at 1, as for CORUM Life, and Linxea's purchase price on its own
        // scale would read as a loss against that unit.
        (value_eur, Decimal::ONE, None, None)
    } else {
        (
            money(line, "shareCount")?,
            money(line, "shareQuotation")?,
            date_field(line, "unitPriceDate")?,
            opt_money(line, "averagePurchasePrice")?,
        )
    };
    Ok(HoldingPayload {
        isin: ISIN_RE.is_match(&code).then(|| code.clone()),
        code,
        label,
        asset_class: security.and_then(|s| s.category.clone()),
        quantity,
        unit_price,
        value_eur,
        euro_fund,
        nav_date,
        average_purchase_price,
    })
}

/// A support held in two pockets is one holding: the units and the value add up, the purchase
/// price is weighted by units, and the newest NAV date is kept.
fn merge(merged: &mut HoldingPayload, other: HoldingPayload) -> Result<()> {
    let overflow = || PortfolioError::format("merged holding overflows");
    let quantity = merged
        .quantity
        .checked_add(other.quantity)
        .ok_or_else(overflow)?;
    let value = merged
        .value_eur
        .checked_add(other.value_eur)
        .ok_or_else(overflow)?;
    merged.average_purchase_price =
        match (merged.average_purchase_price, other.average_purchase_price) {
            (Some(a), Some(b)) if !quantity.is_zero() => Some(
                a.checked_mul(merged.quantity)
                    .zip(b.checked_mul(other.quantity))
                    .and_then(|(x, y)| x.checked_add(y))
                    .and_then(|cost| cost.checked_div(quantity))
                    .ok_or_else(overflow)?
                    .round_dp_with_strategy(8, HALF_UP),
            ),
            _ => None,
        };
    if merged.euro_fund {
        merged.quantity = value;
    } else {
        merged.quantity = quantity;
        if !quantity.is_zero() {
            // Pockets may quote one support at different NAVs: the holding's price is the mean.
            merged.unit_price = value
                .checked_div(quantity)
                .ok_or_else(overflow)?
                .round_dp_with_strategy(8, HALF_UP);
        }
    }
    merged.value_eur = value;
    merged.nav_date = merged.nav_date.take().max(other.nav_date);
    Ok(())
}

fn parse_operations(items: &[Value]) -> Result<Vec<OperationPayload>> {
    let mut seen = HashSet::new();
    items
        .iter()
        .map(|op| {
            let external_id = str_field(op, "operationId")?;
            if !CODE_RE.is_match(&external_id) || !seen.insert(external_id.clone()) {
                return Err(PortfolioError::format("operation id malformed or repeated"));
            }
            Ok(OperationPayload {
                external_id,
                date: date_field(op, "date")?
                    .ok_or_else(|| PortfolioError::format("operation has no date"))?,
                amount_eur: signed(op, "amount")?,
                category: str_field(op, "operationCategoryCode")?,
                label: op
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Opération")
                    .chars()
                    .take(MAX_LABEL_CHARS)
                    .collect(),
            })
        })
        .collect()
}

fn object<'a>(value: &'a Value, key: &str) -> Result<&'a Map<String, Value>> {
    value
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| PortfolioError::format(format!("{key} is not an object")))
}

fn str_field(value: &(impl FieldSource + ?Sized), key: &str) -> Result<String> {
    value
        .field(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| PortfolioError::format(format!("{key} is missing")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BalanceStamp {
    DateOnly,
    Timestamp(DateTime<Utc>),
}

/// Parses a `balanceDate` into its calendar day (`YYYY-MM-DD`) and a chronological timestamp so
/// mixed `T` / space separators, offsets, and date-only values compare by time rather than text.
fn balance_date(value: &(impl FieldSource + ?Sized), key: &str) -> Result<(String, BalanceStamp)> {
    let bad = || PortfolioError::format(format!("{key} is not a date"));
    let raw = str_field(value, key)?;
    let (day_str, rest) = raw.split_at_checked(10).ok_or_else(bad)?;
    let day = NaiveDate::parse_from_str(day_str, "%Y-%m-%d").map_err(|_| bad())?;
    if rest.is_empty() {
        return Ok((day_str.to_owned(), BalanceStamp::DateOnly));
    }
    let time_part = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix(' '))
        .ok_or_else(bad)?;
    let normalized = format!("{day}T{time_part}");
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        return Ok((
            day_str.to_owned(),
            BalanceStamp::Timestamp(dt.with_timezone(&Utc)),
        ));
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(&normalized, fmt) {
            return Ok((day_str.to_owned(), BalanceStamp::Timestamp(naive.and_utc())));
        }
    }
    Err(bad())
}

/// The calendar day of a `YYYY-MM-DD` value, with or without a time after it.
fn date_field(value: &(impl FieldSource + ?Sized), key: &str) -> Result<Option<String>> {
    let bad = || PortfolioError::format(format!("{key} is not a date"));
    match value.field(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let (day, rest) = s.split_at_checked(10).ok_or_else(bad)?;
            if !(rest.is_empty() || rest.starts_with('T') || rest.starts_with(' ')) {
                return Err(bad());
            }
            NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| bad())?;
            Ok(Some(day.to_owned()))
        }
        Some(_) => Err(bad()),
    }
}

fn opt_signed(value: &(impl FieldSource + ?Sized), key: &str) -> Result<Option<Decimal>> {
    match value.field(key) {
        None | Some(Value::Null) => Ok(None),
        // A string where a number belongs means the format moved.
        Some(Value::Number(n)) => {
            let raw = n.to_string();
            let parsed = Decimal::from_str(&raw)
                .or_else(|_| Decimal::from_scientific(&raw))
                .map_err(|_| PortfolioError::format(format!("{key} is not a number")))?;
            // -0 is zero: it must never serialize as "-0.0".
            Ok(Some(if parsed.is_zero() {
                Decimal::ZERO
            } else {
                parsed
            }))
        }
        Some(_) => Err(PortfolioError::format(format!("{key} is not a number"))),
    }
}

fn signed(value: &(impl FieldSource + ?Sized), key: &str) -> Result<Decimal> {
    opt_signed(value, key)?.ok_or_else(|| PortfolioError::format(format!("{key} is missing")))
}

fn opt_money(value: &(impl FieldSource + ?Sized), key: &str) -> Result<Option<Decimal>> {
    match opt_signed(value, key)? {
        Some(d) if d.is_sign_negative() => {
            Err(PortfolioError::format(format!("{key} is negative")))
        }
        other => Ok(other),
    }
}

fn money(value: &(impl FieldSource + ?Sized), key: &str) -> Result<Decimal> {
    opt_money(value, key)?.ok_or_else(|| PortfolioError::format(format!("{key} is missing")))
}

/// A JSON value or object to read a field from.
trait FieldSource {
    fn field(&self, key: &str) -> Option<&Value>;
}

impl FieldSource for Value {
    fn field(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

impl FieldSource for Map<String, Value> {
    fn field(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}
