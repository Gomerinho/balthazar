//! LouvePortfolioCodes: the identifiers Louve Invest hands out, and which Picsou stores as what.

use std::sync::LazyLock;

use regex::Regex;

use crate::ledger::instrument::normalize_isin;

/// A Louve scpiUrlId is a URL slug (aurore, horizon-pierre) that fits louve_fund_code.
static FUND_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[a-z0-9][a-z0-9._-]{0,39}$").expect("valid regex"));

pub fn is_fund_code(code: &str) -> bool {
    FUND_CODE.is_match(code)
}

/// isin_code when it is a real ISIN (shape and ISO 6166 check digit), else None. Louve also puts
/// internal references there (SCPI99990001): the shape of an ISIN, not its check digit.
pub fn isin_or_none(isin_code: Option<&str>) -> Option<String> {
    normalize_isin(isin_code?)
}
