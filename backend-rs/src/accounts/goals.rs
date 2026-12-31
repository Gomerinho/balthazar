//! A goal as `wealth` answers it. Here because the dashboard lists goals too, and `wealth` reads
//! `accounts`: naming its types from here would be a cycle.

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::dto::AccountResponse;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GoalType {
    #[default]
    SavingsTarget,
    RecurringInvestment,
}

impl GoalType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SavingsTarget => "SAVINGS_TARGET",
            Self::RecurringInvestment => "RECURRING_INVESTMENT",
        }
    }

    pub fn from_db(value: &str) -> Self {
        if value == "RECURRING_INVESTMENT" {
            Self::RecurringInvestment
        } else {
            Self::SavingsTarget
        }
    }
}

/// One line of a recurring plan's monthly split.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalAllocationResponse {
    pub ticker: String,
    /// The holding's name in the funded account; the ticker is what identifies the line.
    pub name: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub monthly_amount: Decimal,
}

/// One goal's state; the target figures are absent for a RECURRING_INVESTMENT, which reports
/// monthsLeft 0 and isOnTrack true. allocations is always a list.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalProgressResponse {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub goal_type: GoalType,
    /// The target machinery. All null for a RECURRING_INVESTMENT — discriminate on `type`, which is
    /// always present, rather than on which of these happens to be missing.
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub target_amount: Option<Decimal>,
    pub deadline: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
    pub history_start_month: Option<String>,
    pub accounts: Vec<AccountResponse>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub current_total: Decimal,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub percent_complete: Option<Decimal>,
    /// Primitives on the backend, so they cannot be dropped from the JSON: a recurring plan reports
    /// 0 and true. Meaningless for it — never render them without checking `type` first.
    pub months_left: i64,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub monthly_needed: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub avg_monthly_contribution: Option<Decimal>,
    pub is_on_track: bool,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub surplus: Option<Decimal>,
    /// RECURRING_INVESTMENT only.
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub monthly_amount: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub expected_return: Option<Decimal>,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    /// Where the monthly amount goes. **Always an array** — empty for a savings target and for a
    /// plan nobody has detailed, never omitted. The backend sends `[]` on purpose here, against its
    /// own `non_null` rule, precisely so this can be mapped over without a guard.
    pub allocations: Vec<GoalAllocationResponse>,
}
