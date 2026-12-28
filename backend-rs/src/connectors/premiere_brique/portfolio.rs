//! The one `CROWDFUNDING` account an import writes: a line per project still owing capital and per
//! subscription to a project still collecting.
//!
//! A line is a product (`OPERATION` or `RENTAL`) and a project: a new subscription to a funded
//! project adds to its loan, and the sidecar's loan id, which carries the collection date, is not
//! the line's identity. A line is valued at the capital still owed and costs the same, so capital
//! already repaid never shows as a loss: the interest the loans pay is in the wallet's
//! transactions.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};

use super::names::display_name_or;
use super::sync::{Loan, PROVIDER, PendingSubscription, project_key};
use crate::ledger::model::HoldingDraft;
use crate::ledger::providers;

/// Every line's ticker starts with it; `providers::is_fund_code` keeps it away from any quote.
const TICKER_PREFIX: &str = providers::PREMIERE_BRIQUE_LINE_PREFIX;
const SUBSCRIPTION_PREFIX: &str = "LPB-SUB-";
/// `account_holding.name` is a VARCHAR(255).
const NAME_MAX: usize = 255;
const OPERATION: &str = "OPERATION";

/// A line's identity: the product and the project key.
pub(super) type LineKey = (String, String);

pub(super) fn line_key(kind: Option<&str>, project: &str) -> LineKey {
    (
        kind.unwrap_or(OPERATION).to_uppercase(),
        project_key(project),
    )
}

fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))[..16].to_uppercase()
}

/// `LPB-OPERATION-<hash of the project key>`: the same project keeps the same line.
pub(super) fn loan_ticker((kind, key): &LineKey) -> String {
    format!("{TICKER_PREFIX}{kind}-{}", digest(key))
}

/// A subscription's ticker, from its project key.
fn subscription_ticker(project: &str) -> String {
    format!("{SUBSCRIPTION_PREFIX}{}", digest(&project_key(project)))
}

/// A line at `value`, costing the same: no gain, no loss. Its name is shown without emoji (the
/// provider's name when nothing else is left); its ticker keeps the project key.
fn line(ticker: String, name: &str, value: Decimal, synced_at: DateTime<Utc>) -> HoldingDraft {
    HoldingDraft {
        ticker,
        name: Some(
            display_name_or(name, PROVIDER)
                .chars()
                .take(NAME_MAX)
                .collect(),
        ),
        quantity: Decimal::ONE,
        average_buy_in: Some(value),
        current_price: Some(value),
        quote_currency: Some("EUR".to_owned()),
        provider_value_eur: Some(value),
        provider_price_date: None,
        provider_pnl_eur: Some(Decimal::ZERO),
        last_synced_at: Some(synced_at),
        provider_wealth_tier: None,
        isin: None,
    }
}

/// A subscription's line, at the amount subscribed, keyed by `project` and shown as `name`.
pub fn subscription_line(
    project: &str,
    name: &str,
    amount: Decimal,
    synced_at: DateTime<Utc>,
) -> HoldingDraft {
    line(subscription_ticker(project), name, amount, synced_at)
}

/// Whether a stored line is a subscription's.
pub fn is_subscription(ticker: &str) -> bool {
    ticker.starts_with(SUBSCRIPTION_PREFIX)
}

/// The lines a snapshot writes: a project's loans add up into one line (the sidecar may list it
/// under two collection dates), and a repaid project gets none. `subscriptions` is None when this
/// read cannot be trusted with them: the subscription lines known before it (`stored`) are then
/// kept, unless their project has a loan by now.
pub fn lines(
    loans: &[Loan],
    subscriptions: Option<&Vec<PendingSubscription>>,
    stored: &[HoldingDraft],
    synced_at: DateTime<Utc>,
) -> Vec<HoldingDraft> {
    let mut order: Vec<LineKey> = Vec::new();
    let mut projects: HashMap<LineKey, (&str, Decimal)> = HashMap::new();
    for loan in loans {
        let key = line_key(loan.kind.as_deref(), &loan.name);
        let (_, value) = projects.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            (&loan.name, Decimal::ZERO)
        });
        *value += loan.value_eur;
    }
    let mut drafts: Vec<HoldingDraft> = order
        .iter()
        .filter_map(|key| {
            let (name, value) = projects[key];
            (value > Decimal::ZERO).then(|| line(loan_ticker(key), name, value, synced_at))
        })
        .collect();
    // A subscription whose project already has a loan is that loan: the collection closed,
    // whatever the wallet's label made of the name.
    let with_loan: HashSet<String> = loans.iter().map(|l| project_key(&l.name)).collect();
    let with_loan_tickers: HashSet<String> =
        loans.iter().map(|l| subscription_ticker(&l.name)).collect();
    // Two subscriptions with one key add up, read now or carried over from before.
    let mut pending: Vec<HoldingDraft> = Vec::new();
    let mut add = |ticker: String, name: &str, amount: Decimal| match pending
        .iter_mut()
        .find(|d| d.ticker == ticker)
    {
        Some(draft) => {
            let amount = draft.provider_value_eur.unwrap_or_default() + amount;
            draft.average_buy_in = Some(amount);
            draft.current_price = Some(amount);
            draft.provider_value_eur = Some(amount);
        }
        None => pending.push(line(ticker, name, amount, synced_at)),
    };
    match subscriptions {
        Some(subscriptions) => {
            for subscription in subscriptions {
                if !with_loan.contains(&project_key(&subscription.project)) {
                    add(
                        subscription_ticker(&subscription.project),
                        &subscription.project,
                        subscription.amount_eur,
                    );
                }
            }
        }
        None => {
            for kept in stored
                .iter()
                .filter(|h| is_subscription(&h.ticker) && !with_loan_tickers.contains(&h.ticker))
            {
                add(
                    kept.ticker.clone(),
                    kept.name.as_deref().unwrap_or_default(),
                    kept.provider_value_eur.unwrap_or_default(),
                );
            }
        }
    }
    if subscriptions.is_none() {
        // Carried over, not confirmed by this read: each keeps the time it was last seen.
        for draft in &mut pending {
            if let Some(kept) = stored.iter().find(|h| h.ticker == draft.ticker) {
                draft.last_synced_at = kept.last_synced_at;
            }
        }
    }
    drafts.extend(pending);
    drafts
}
