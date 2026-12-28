//! The wallet's operations as transactions, gross, the CSG / CRDS and income tax LPB withholds on
//! each repayment written as lines of their own.
//!
//! Every successful operation is one transaction, so the transactions add up to the wallet. Its
//! key hashes the amount and execution time, numbered when several operations share both (see
//! `keys`), not the label: a label LPB rewords (a project renamed, an emoji added) does not make
//! the history new again.
//!
//! Most of a repayment is the member's own capital coming back from the loan. A repayment takes
//! the schedule's loan instalment of its project and rank for exactly its gross amount, or within
//! 5 cents when that line is the only one there. Its capital is then a transaction of its own, a
//! move from the loan like the subscription that lent it, and the rest (interest, bonus, penalty)
//! is gross capital income; a capital of 0 (an interest-only instalment) makes it all interest.
//! A repayment with no such line is one gross move from the loan: it is mostly capital. One
//! already stored whole is never split later, nor one stored split written whole.
//!
//! LPB debits the withholdings as operations that name no project: they are tied to their
//! repayment by time, only to say which repayment they were taken on. Taken in time order, each
//! goes to the latest repayment of the same Paris day that has none of its kind yet; one with no
//! such repayment keeps LPB's label alone. Only the withholdings in the export are written: a
//! non-resident has none, a member exempted from the income-tax advance has no income-tax line.
//! Only operations that went through are paired: when the latest repayment of the day still
//! waiting for a withholding is pending, or a pending one shares its instant, the withholding
//! names none rather than risk the wrong one (a late withholding behind a pending repayment of
//! another project then keeps LPB's label alone).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::ledger::bank_import::sha256_hex;
use crate::ledger::sidecar::SidecarTransaction;
use unicode_normalization::UnicodeNormalization;

use super::names::display_name_or;
use super::sync::project_key;

/// Moves between the member's bank and the wallet: the bank's side can pair with them.
const BANK_TRANSFER_KINDS: [&str; 2] = ["TOP_UP", "WITHDRAWAL"];
/// Moves between the wallet and a loan, whose account holds no transactions: nothing pairs with
/// them, and nothing must (`LOAN` keeps them out of the budget and out of transfer pairing).
const LOAN_TRANSFER_KINDS: [&str; 2] = ["SUBSCRIPTION", "SUBSCRIPTION_CANCELLED"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletOperation {
    pub operation_id: String,
    pub kind: String,
    pub label: String,
    pub amount_eur: Decimal,
    pub succeeded: bool,
    /// LPB's own word: "Réussi", "Échec", or one not seen yet.
    pub status: String,
    /// Paris time, offset included.
    pub executed_at: DateTime<FixedOffset>,
    /// A repayment's project and instalment rank, read from its label.
    pub project: Option<String>,
    pub instalment_number: Option<u32>,
}

/// A line of the schedule; only what splits a repayment is read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instalment {
    pub project: String,
    /// "OPERATION" or "RENTAL": only a loan's schedule splits a repayment (a rental one has not
    /// been seen on a live account).
    pub kind: String,
    pub number: Option<u32>,
    pub amount_eur: Option<Decimal>,
    pub capital_eur: Option<Decimal>,
}

/// What a split repayment's capital line adds to its label.
const CAPITAL_SUFFIX: &str = " (capital)";
/// Between a withholding's label and that of the repayment it was taken on.
const REPAYMENT_SEPARATOR: &str = " · ";
/// How far a repayment may be from its instalment's amount and still take it, when it is the only
/// line of its project and rank (a rounding: a live account had one, on an extended instalment).
/// A repayment paid in two parts is far more than this from its line.
const ROUNDING_GAP: Decimal = Decimal::from_parts(5, 0, 0, false, 2);

/// The capital part of each loan instalment, by project key and rank, with its gross amount,
/// and how many lines the schedule has at that project and rank.
struct Schedule {
    usable: HashMap<(String, u32), Vec<(Decimal, Decimal)>>,
    lines_at: HashMap<(String, u32), usize>,
}

impl Schedule {
    fn new(instalments: &[Instalment]) -> Self {
        let mut usable: HashMap<(String, u32), Vec<(Decimal, Decimal)>> = HashMap::new();
        let mut lines_at: HashMap<(String, u32), usize> = HashMap::new();
        // Paid or not yet marked so: the wallet may credit a repayment before the schedule says
        // it is paid, and the project, rank and amount already tie the two.
        for line in instalments.iter().filter(|i| i.kind == "OPERATION") {
            let Some(number) = line.number else {
                continue;
            };
            let key = (project_key(&line.project), number);
            *lines_at.entry(key.clone()).or_default() += 1;
            // A capital of 0 is an interest-only instalment (a loan repaid in fine).
            if let (Some(amount), Some(capital)) = (line.amount_eur, line.capital_eur)
                && capital >= Decimal::ZERO
                && capital <= amount
            {
                usable.entry(key).or_default().push((amount, capital));
            }
        }
        Self { usable, lines_at }
    }

    /// The capital of the repayment, taken from the schedule so no other repayment gets it: the
    /// line of its project and rank for exactly its amount, or, when that line is the only one
    /// there and `alone` (no other repayment of that project and rank, as for one paid in two
    /// parts), within a rounding gap of it.
    /// `reserved`: the repayment was stored split by an earlier read, so it keeps the line it took
    /// then, by rounding included, whatever the schedule or the other repayments look like now.
    fn take_capital(
        &mut self,
        repayment: &WalletOperation,
        alone: bool,
        reserved: bool,
    ) -> Option<Decimal> {
        let key = (
            project_key(repayment.project.as_deref()?),
            repayment.instalment_number?,
        );
        let only_line = reserved || (alone && self.lines_at.get(&key) == Some(&1));
        let lines = self.usable.get_mut(&key)?;
        let amount = repayment.amount_eur;
        let at = lines.iter().position(|(a, _)| *a == amount).or_else(|| {
            lines
                .iter()
                .position(|(a, c)| only_line && (*a - amount).abs() <= ROUNDING_GAP && *c <= amount)
        })?;
        Some(lines.swap_remove(at).1)
    }
}

fn is_withholding(kind: &str) -> bool {
    matches!(kind, "CSG_CRDS" | "INCOME_TAX")
}

/// Time order; at one instant a repayment comes before its withholdings, then the id decides,
/// so two reads of one history pair it the same way.
fn chronological(a: &&WalletOperation, b: &&WalletOperation) -> Ordering {
    a.executed_at
        .cmp(&b.executed_at)
        .then_with(|| (a.kind != "REPAYMENT").cmp(&(b.kind != "REPAYMENT")))
        .then_with(|| a.operation_id.cmp(&b.operation_id))
}

/// "Échec", however LPB writes it: composed or not, with or without its accent.
fn failed(op: &WalletOperation) -> bool {
    let status: String = op
        .status
        .trim()
        .nfc()
        .flat_map(char::to_lowercase)
        .collect();
    status.starts_with("échec") || status.starts_with("echec")
}

/// Each operation's key, in `operations`' order: the amount and the execution instant (in UTC,
/// so the offset the sidecar writes it with does not matter), numbered when several operations
/// share both, in an order that does not depend on the export's: the successful ones first, then
/// the kind, the project, the instalment rank and the sidecar's id. Successful operations hold
/// the numbers 1..k, so a pending or failed one, appearing or changing, never moves a stored
/// key. A number written under any of its forms (`#n`, `#n:capital`, `#n:interest`) is never
/// written again, whatever operation holds it now, so the gross amounts are always right.
///
/// `stored` holds the description of each transaction already written, by key: an operation takes
/// back the number its label is stored under, so one that was pending beside it and succeeds later
/// gets a number of its own, whatever that order says. The label is not hashed: a reworded one
/// changes no key (at most, it leaves operations sharing an amount and a second in that order).
pub(super) fn keys(
    operations: &[WalletOperation],
    stored: &HashMap<String, String>,
) -> Vec<String> {
    let content = |op: &WalletOperation| {
        format!(
            "{}|{}",
            op.amount_eur.normalize(),
            op.executed_at.with_timezone(&Utc).to_rfc3339()
        )
    };
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, op) in operations.iter().enumerate() {
        groups.entry(content(op)).or_default().push(index);
    }
    let mut keys = vec![String::new(); operations.len()];
    for (content, mut members) in groups {
        // The successful ones first, whatever their kind: they hold 1..k whatever the export's
        // order or the operations still pending or failed, and one more success only adds a
        // number. The sidecar's id, which numbers twins in the export's order, only breaks the
        // last ties.
        members.sort_by_cached_key(|&i| {
            let op = &operations[i];
            (
                if op.succeeded {
                    0
                } else if failed(op) {
                    2
                } else {
                    1
                },
                op.kind.clone(),
                project_key(op.project.as_deref().unwrap_or_default()),
                op.instalment_number,
                op.operation_id.clone(),
            )
        });
        let mut numbers: Vec<String> = (1..=members.len())
            .map(|number| sha256_hex(&format!("{content}|{number}"))[..24].to_owned())
            .collect();
        numbers.retain(|key| {
            let Some(label) = stored_label(stored, key) else {
                return true;
            };
            let own = members.iter().position(|&i| {
                let op = &operations[i];
                op.succeeded && is_label_of(op, label)
            });
            if let Some(at) = own {
                keys[members.remove(at)].clone_from(key);
            }
            own.is_none()
        });
        for (key, index) in numbers.into_iter().zip(members) {
            keys[index] = key;
        }
    }
    keys
}

/// The description a number is stored under, in any of its forms, without what a split adds.
fn stored_label<'a>(stored: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    stored
        .get(key)
        .or_else(|| stored.get(&format!("{key}:interest")))
        .map(String::as_str)
        .or_else(|| {
            let capital = stored.get(&format!("{key}:capital"))?;
            Some(capital.strip_suffix(CAPITAL_SUFFIX).unwrap_or(capital))
        })
}

/// Whether `stored` is the description this operation was written with: its label, followed for a
/// withholding by the repayment it was taken on.
fn is_label_of(op: &WalletOperation, stored: &str) -> bool {
    let label = display_name_or(&op.label, super::sync::PROVIDER);
    stored
        .strip_prefix(&label)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(REPAYMENT_SEPARATOR))
}

/// The sidecar import's category hint: a move to or from the bank (`TRANSFER`) or a loan
/// (`LOAN`), a tax, capital income, or none (left to the rules). A repayment's own hint is set
/// where it is split.
fn hint(op: &WalletOperation) -> Option<&'static str> {
    let kind = op.kind.as_str();
    if BANK_TRANSFER_KINDS.contains(&kind) {
        Some("TRANSFER")
    } else if LOAN_TRANSFER_KINDS.contains(&kind) {
        Some("LOAN")
    } else if is_withholding(kind) {
        Some("TAX")
    } else if kind == "WALLET_INTEREST" {
        Some("INCOME")
    } else {
        None
    }
}

fn row(
    id: String,
    op: &WalletOperation,
    description: String,
    amount: Decimal,
    kind: Option<&str>,
) -> SidecarTransaction {
    SidecarTransaction {
        external_id: Some(id),
        date: Some(op.executed_at.date_naive()),
        description: Some(description),
        amount: Some(amount),
        counterparty: None,
        kind: kind.map(str::to_owned),
        currency: Some("EUR".to_owned()),
    }
}

/// For each withholding (its index in `live`), the repayment it was taken on, if any.
fn pair_withholdings(live: &[&WalletOperation]) -> HashMap<usize, usize> {
    let mut repayment_of: HashMap<usize, usize> = HashMap::new();
    // (repayment, withholding kind) already paired: each repayment takes one of each kind.
    let mut taken: HashSet<(usize, &str)> = HashSet::new();
    let mut same_instant: HashMap<(&str, DateTime<FixedOffset>), usize> = HashMap::new();
    for w in live
        .iter()
        .filter(|w| w.succeeded && is_withholding(&w.kind))
    {
        *same_instant
            .entry((w.kind.as_str(), w.executed_at))
            .or_default() += 1;
    }
    for (index, op) in live.iter().enumerate() {
        if !is_withholding(&op.kind) || !op.succeeded {
            continue;
        }
        let day = op.executed_at.date_naive();
        // The latest repayment of the day still waiting for this kind. If it has not gone through
        // yet, the withholding names none: that repayment may yet fail, a label once written is
        // not rewritten, and an earlier repayment would be the wrong one.
        let waiting =
            |i: usize| live[i].kind == "REPAYMENT" && !taken.contains(&(i, op.kind.as_str()));
        let open = |i: usize| waiting(i) && live[i].succeeded;
        let same_day = || {
            (0..index)
                .rev()
                .take_while(|&i| live[i].executed_at.date_naive() == day)
        };
        let Some(repayment) = same_day().find(|&i| waiting(i)).filter(|&i| open(i)) else {
            continue;
        };
        // Two repayments at the same instant, both waiting for this kind, or two withholdings of
        // this kind at this instant: which belongs to which is not known, so it names none.
        // A pending one at that instant counts too, whatever the ids say.
        let tied = same_day()
            .filter(|&i| waiting(i) && live[i].executed_at == live[repayment].executed_at)
            .count()
            > 1
            || same_instant.get(&(op.kind.as_str(), op.executed_at)) > Some(&1);
        if !tied {
            repayment_of.insert(index, repayment);
            taken.insert((repayment, op.kind.as_str()));
        }
    }
    repayment_of
}

/// The transactions the successful operations make. `stored` holds the keys and descriptions of the
/// transactions already written: a repayment stored whole is not split later, one stored split is
/// not written whole.
pub fn transactions(
    operations: &[WalletOperation],
    instalments: &[Instalment],
    stored: &HashMap<String, String>,
) -> Vec<SidecarTransaction> {
    let mut schedule = Schedule::new(instalments);
    let mut keyed: Vec<(&WalletOperation, String)> = operations
        .iter()
        .zip(keys(operations, stored))
        .filter(|(op, _)| !failed(op))
        .collect();
    keyed.sort_by(|a, b| chronological(&a.0, &b.0));
    let live: Vec<&WalletOperation> = keyed.iter().map(|(op, _)| *op).collect();
    let repayment_of = pair_withholdings(&live);
    let mut repayments_at: HashMap<(String, Option<u32>), usize> = HashMap::new();
    // Pending ones count too: a second part still pending is a second part.
    for op in live.iter().filter(|o| o.kind == "REPAYMENT") {
        let rank = (
            project_key(op.project.as_deref().unwrap_or_default()),
            op.instalment_number,
        );
        *repayments_at.entry(rank).or_default() += 1;
    }
    let rank_of = |op: &WalletOperation| {
        (
            project_key(op.project.as_deref().unwrap_or_default()),
            op.instalment_number,
        )
    };
    // First, every repayment already stored that took a line (split: `<key>:capital`; interest
    // only: `<key>:interest`) takes it back, rounding included, before a new repayment of the same
    // rank can claim it. One stored whole (`<key>` alone) matched no line: it reserves none.
    let mut settled: HashSet<usize> = HashSet::new();
    for (index, (op, key)) in keyed.iter().enumerate() {
        if !op.succeeded || op.kind != "REPAYMENT" {
            continue;
        }
        let allocated = stored.contains_key(&format!("{key}:capital"))
            || stored.contains_key(&format!("{key}:interest"));
        if allocated {
            // Reserved: the line it took then, rounding included, whatever `alone` says now.
            schedule.take_capital(op, false, true);
        }
        if allocated || stored.contains_key(key) {
            settled.insert(index);
        }
    }
    // A withholding's label names the repayment it was taken on.
    let description_of = |index: usize, label: &str| match repayment_of.get(&index) {
        Some(&r) => format!(
            "{label}{REPAYMENT_SEPARATOR}{}",
            display_name_or(&live[r].label, super::sync::PROVIDER)
        ),
        None => label.to_owned(),
    };
    let mut rows = Vec::new();
    for (index, (op, key)) in keyed.iter().enumerate() {
        if !op.succeeded {
            continue;
        }
        // A number already written, under any of its forms, stays as written, whatever operation
        // holds it now: what is stored under one number always adds up to one amount (the
        // operations sharing a number share an amount), so nothing is ever counted twice.
        let capital_key = format!("{key}:capital");
        let interest_key = format!("{key}:interest");
        if stored.contains_key(&capital_key) || stored.contains_key(&interest_key) {
            continue;
        }
        let label = display_name_or(&op.label, super::sync::PROVIDER);
        let mut amount = op.amount_eur;
        let mut kind = hint(op);
        if op.kind == "REPAYMENT" {
            // A repayment already stored whole stays so (and is skipped as stored).
            let capital = if settled.contains(&index) {
                None
            } else {
                let alone = repayments_at.get(&rank_of(op)) == Some(&1);
                schedule.take_capital(op, alone, false)
            };
            match capital {
                Some(capital) if capital.is_zero() => {
                    // An interest-only instalment: all interest, under its own key, which tells
                    // it from a repayment stored whole and reserves its line on later reads.
                    rows.push(row(
                        interest_key,
                        op,
                        description_of(index, &label),
                        amount,
                        Some("INCOME"),
                    ));
                    continue;
                }
                Some(capital) => {
                    rows.push(row(
                        capital_key,
                        op,
                        format!("{label}{CAPITAL_SUFFIX}"),
                        capital,
                        Some("LOAN"),
                    ));
                    amount -= capital;
                    if amount.is_zero() {
                        continue;
                    }
                    kind = Some("INCOME");
                }
                None => kind = Some("LOAN"),
            }
        }
        rows.push(row(
            key.clone(),
            op,
            description_of(index, &label),
            amount,
            kind,
        ));
    }
    rows
}
