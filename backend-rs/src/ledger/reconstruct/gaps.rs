//! Which lines keep a securities account's history from being drawn (#1513). The replay skips a
//! day on which one held line has no price rather than draw it short; this says which lines did,
//! and over which period, so the member knows why the curve starts late. Nothing is estimated:
//! the days stay undrawn.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{Days, NaiveDate};
use chrono_tz::Tz;
use rust_decimal::Decimal;
use serde::Serialize;

use super::{FollowedLine, Position, Purpose, counted_cash, securities};
use crate::db::DbHandle;
use crate::error::AppResult;
use crate::ledger::model::{Account, AccountType};
use crate::ledger::prices::{PriceRead, Quote};
use crate::ledger::sync_values::java_is_blank;
use crate::ledger::{holdings, snapshots, transactions};

/// A line without a price over a period the history would otherwise have drawn.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpricedLine {
    pub ticker: String,
    pub name: Option<String>,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// The lines that keep the account's past days undrawn, oldest period first. Read only: replays
/// the trades against the stored prices, asks no provider and writes nothing. Anchored as the
/// rebuild after a price alias is ([`super::rebuild_securities_history`]), on the latest stored
/// day: a line that following a price settles here is one that rebuild draws, but on the days
/// a held line has neither a price of its own nor one from the instrument it follows.
pub async fn unpriced_lines(
    conn: &mut DbHandle<'_>,
    account: &Account,
    today: NaiveDate,
    zone: Tz,
) -> AppResult<Vec<UnpricedLine>> {
    if !matches!(
        account.account_type,
        AccountType::Pea | AccountType::CompteTitres
    ) {
        return Ok(Vec::new());
    }
    let ledger = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    if ledger.is_empty() {
        return Ok(Vec::new());
    }
    let Some(anchor) =
        snapshots::find_latest_on_or_before(&mut *conn, account.id, today, None).await?
    else {
        return Ok(Vec::new());
    };
    let as_of = anchor.date;
    // Known cash says the positions were read in full, so shares that left without a trade are
    // taken off, as in the rebuild: a price for them would draw no day.
    let cash = counted_cash(&mut *conn, account, &ledger, as_of).await?;
    let replay = securities(
        conn,
        account,
        &NoAmounts,
        &ledger,
        as_of,
        zone,
        &cash,
        &HashMap::new(),
        Purpose::Gaps,
    )
    .await?;
    let Some(first_day) = replay.from else {
        return Ok(Vec::new());
    };
    // A stored row is drawn whatever the replay finds: it is no gap, but it does not break one.
    // Nor is a day left out because the orders of a line contradict its prices: they are there,
    // and none to follow would draw it.
    let mut no_gap: HashSet<NaiveDate> =
        snapshots::find_by_account_between(&mut *conn, account.id, first_day, as_of - Days::new(1))
            .await?
            .into_iter()
            .map(|row| row.date)
            .collect();
    no_gap.extend(&replay.withheld);
    let held = holdings::find_by_account(&mut *conn, account.id).await?;
    // The replay reads prices under the exact tickers of the trades and holdings: so does this.
    let mut spellings: HashMap<String, BTreeSet<String>> = HashMap::new();
    for ticker in ledger
        .iter()
        .filter_map(|tx| tx.ticker.as_ref())
        .chain(held.iter().map(|h| &h.ticker))
    {
        spellings
            .entry(ticker.to_uppercase())
            .or_default()
            .insert(ticker.clone());
    }
    // The replay also reads a holding's prices under its ISIN.
    for h in &held {
        if let Some(isin) = &h.isin {
            spellings
                .entry(h.ticker.to_uppercase())
                .or_default()
                .insert(isin.to_uppercase());
        }
    }
    let prices = line_prices(conn, account.member_id, &replay.unpriced, &spellings, as_of).await?;
    let found = periods(&replay.unpriced, &no_gap, &prices, &replay.misled, as_of);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    // The line's name as the trades last gave it, else as the account holds it today.
    let mut names: HashMap<String, String> = held
        .into_iter()
        .filter_map(|h| {
            Some((
                h.ticker.to_uppercase(),
                h.name.filter(|n| !java_is_blank(n))?,
            ))
        })
        .collect();
    let mut rows: Vec<_> = ledger.iter().collect();
    rows.sort_by_key(|tx| tx.date);
    for tx in rows {
        if let (Some(ticker), Some(name)) = (&tx.ticker, &tx.name)
            && !java_is_blank(name)
        {
            names.insert(ticker.to_uppercase(), name.clone());
        }
    }
    Ok(found
        .into_iter()
        .map(|(ticker, from, to)| UnpricedLine {
            name: names.get(&ticker.to_uppercase()).cloned(),
            ticker,
            from,
            to,
        })
        .collect())
}

/// The held lines without a price on `day`, read as [`super::value_on`] and
/// [`super::followed_on`] read them: a line taken off whole, or counted at today's figure, needs
/// none, and one whose prices its orders contradict has them. Upper-cased, as aliases are keyed:
/// `abc` and `ABC` are one line to follow.
pub(super) fn unpriced_on(
    day: NaiveDate,
    held: &BTreeMap<String, Position>,
    excess: &HashMap<String, Decimal>,
    fixed_tickers: &HashSet<String>,
    following: &[FollowedLine],
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
    contradicted: &HashSet<(String, NaiveDate)>,
) -> Vec<String> {
    let mut lines: Vec<String> = held
        .iter()
        .filter(|(ticker, position)| {
            let upper = ticker.to_uppercase();
            let quantity = position.quantity - excess.get(&upper).copied().unwrap_or_default();
            let key = ((*ticker).clone(), day);
            quantity > Decimal::ZERO
                && !fixed_tickers.contains(&upper)
                && !prices_map.contains_key(&key)
                && !contradicted.contains(&key)
        })
        .map(|(ticker, _)| ticker.to_uppercase())
        .collect();
    lines.extend(
        following
            .iter()
            .filter(|line| line.from <= day && !prices_map.contains_key(&(line.key.clone(), day)))
            .map(|line| line.key.to_uppercase()),
    );
    lines
}

/// A run without a price at least this long is named even when the line is priced again later
/// (a source that starts late, a long suspension): a monthly price is not, a short outage neither.
const LONG_RUN_DAYS: i64 = 45;

/// The longest a market usually closes, weekend included: a line whose usual gap between prices is
/// longer (a weekly, monthly or quarterly fund) is priced rarely, not missing a quote.
const LONGEST_CLOSURE_DAYS: i64 = 5;

/// What the stored prices of a line, or of the instrument it follows, say about its runs without
/// one: the last day priced, and the usual days between two prices (a quarterly fund's is about
/// 91), read only for a line without a price for longer than [`LONGEST_CLOSURE_DAYS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinePrices {
    last: NaiveDate,
    usual_gap: Option<i64>,
}

/// The maximal runs of consecutive days each line was held without a price.
fn runs_of(
    unpriced: &BTreeMap<NaiveDate, Vec<String>>,
) -> BTreeMap<&str, Vec<(NaiveDate, NaiveDate)>> {
    let mut runs: BTreeMap<&str, Vec<(NaiveDate, NaiveDate)>> = BTreeMap::new();
    for (day, lines) in unpriced {
        for line in lines.iter().collect::<BTreeSet<_>>() {
            let line_runs = runs.entry(line.as_str()).or_default();
            match line_runs.last_mut() {
                Some((_, end)) if *end + Days::new(1) == *day => *end = *day,
                _ => line_runs.push((*day, *day)),
            }
        }
    }
    runs
}

fn days_in((start, end): (NaiveDate, NaiveDate)) -> i64 {
    (end - start).num_days() + 1
}

/// [`LinePrices`] of each line held without a price, by upper-cased line. Prices are read under
/// the keys the replay reads them under, each exact spelling of the line and the instrument it
/// follows, so the `(ticker, date)` index serves both queries. Every price date is read only for
/// the lines whose usual gap matters: a run longer than a market closure, or prices that stopped
/// long before `as_of`.
async fn line_prices(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    unpriced: &BTreeMap<NaiveDate, Vec<String>>,
    spellings: &HashMap<String, BTreeSet<String>>,
    as_of: NaiveDate,
) -> AppResult<HashMap<String, LinePrices>> {
    let runs = runs_of(unpriced);
    if runs.is_empty() {
        return Ok(HashMap::new());
    }
    let aliases = crate::accounts::price_alias::aliases_of(&mut *conn, member_id).await?;
    let keys_of = |line: &str| -> Vec<String> {
        let mut keys: Vec<String> = spellings.get(line).into_iter().flatten().cloned().collect();
        keys.extend(aliases.get(line).cloned());
        keys
    };
    let keys: Vec<String> = runs
        .keys()
        .flat_map(|line| keys_of(line))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let rows: Vec<(String, NaiveDate)> = crate::db::query_as(crate::db::sql!(
        "SELECT ticker, MAX(date) FROM price_snapshot WHERE ticker IN (SELECT value FROM json_each(?1)) GROUP BY ticker"
    ))
    .bind(&keys)
    .fetch_all(&mut *conn)
    .await?;
    let last_by_key: HashMap<String, NaiveDate> = rows.into_iter().collect();
    let last_of = |line: &str| {
        keys_of(line)
            .iter()
            .filter_map(|k| last_by_key.get(k))
            .max()
            .copied()
    };
    // Too long for a weekend or a holiday: is it longer than the line's usual gap too?
    let spaced: Vec<&str> = runs
        .iter()
        .filter(|(line, line_runs)| {
            last_of(line).is_some_and(|last| {
                line_runs.iter().any(|run| {
                    days_in(*run) > LONGEST_CLOSURE_DAYS
                        || (last < run.1 && (as_of - last).num_days() >= LONG_RUN_DAYS)
                })
            })
        })
        .map(|(line, _)| *line)
        .collect();
    let mut dates_by_key: HashMap<String, Vec<NaiveDate>> = HashMap::new();
    if !spaced.is_empty() {
        let spaced_keys: Vec<String> = spaced
            .iter()
            .flat_map(|line| keys_of(line))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let rows: Vec<(String, NaiveDate)> = crate::db::query_as(crate::db::sql!(
            "SELECT ticker, date FROM price_snapshot WHERE ticker IN (SELECT value FROM json_each(?1))"
        ))
        .bind(&spaced_keys)
        .fetch_all(&mut *conn)
        .await?;
        for (key, date) in rows {
            dates_by_key.entry(key).or_default().push(date);
        }
    }
    Ok(runs
        .keys()
        .filter_map(|line| {
            let last = last_of(line)?;
            let dates: BTreeSet<NaiveDate> = keys_of(line)
                .iter()
                .filter_map(|k| dates_by_key.get(k))
                .flatten()
                .copied()
                .collect();
            Some((
                (*line).to_owned(),
                LinePrices {
                    last,
                    usual_gap: usual_gap(&dates),
                },
            ))
        })
        .collect())
}

/// The median number of days between two consecutive prices; none under two prices.
fn usual_gap(dates: &BTreeSet<NaiveDate>) -> Option<i64> {
    let mut gaps: Vec<i64> = dates
        .iter()
        .zip(dates.iter().skip(1))
        .map(|(a, b)| (*b - *a).num_days())
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_unstable();
    Some(gaps[gaps.len() / 2])
}

/// Each line's periods without a price, cut to the unstored days that only blocking lines kept
/// undrawn. A run blocks when the line (or the instrument it follows) never had a price, when its
/// prices stopped before the run's end and none came since for a long gap (a delisted share), or
/// when the run itself lasts a long gap (a source that starts late, a long suspension), or when it
/// is a holding of `misled`, whose orders contradict the price the line follows. A long gap
/// is at least [`LONG_RUN_DAYS`] and three times the line's usual gap between prices, so the
/// weekend before an `as_of` whose prices are not stored yet is no delisting. A weekend, a
/// holiday, a missed quote, a short outage or a fund priced once a month or a quarter are no line
/// to report, and a day one of them leaves undrawn is not the reported line's doing, except the
/// fund: undrawn on most days, it would hide a line it is held with. Every blocking line
/// of a day is named, so settling one never leaves the member before a curve still empty for
/// another blocking line; a rarely priced fund still leaves its own days undrawn.
fn periods(
    unpriced: &BTreeMap<NaiveDate, Vec<String>>,
    stored: &HashSet<NaiveDate>,
    prices: &HashMap<String, LinePrices>,
    misled: &HashMap<String, Vec<(NaiveDate, NaiveDate)>>,
    as_of: NaiveDate,
) -> Vec<(String, NaiveDate, NaiveDate)> {
    let runs = runs_of(unpriced);
    let follows_the_wrong_price = |line: &str, run: (NaiveDate, NaiveDate)| {
        misled
            .get(line)
            .is_some_and(|held| held.iter().any(|h| h.0 <= run.1 && run.0 <= h.1))
    };
    let blocking = |line: &str, run: (NaiveDate, NaiveDate)| match prices.get(line) {
        None => true,
        Some(_) if follows_the_wrong_price(line, run) => true,
        Some(p) => {
            let long = LONG_RUN_DAYS.max(3 * p.usual_gap.unwrap_or_default());
            (p.last < run.1 && (as_of - p.last).num_days() >= long) || days_in(run) >= long
        }
    };
    let blocks = |line: &str, day: NaiveDate| {
        runs.get(line).is_some_and(|line_runs| {
            line_runs
                .iter()
                .any(|run| blocking(line, *run) && run.0 <= day && day <= run.1)
        })
    };
    let rarely_priced = |line: &str| {
        prices
            .get(line)
            .and_then(|p| p.usual_gap)
            .is_some_and(|gap| gap > LONGEST_CLOSURE_DAYS)
    };
    let mut found = Vec::new();
    for (line, line_runs) in &runs {
        for (start, end) in line_runs.iter().filter(|run| blocking(line, **run)) {
            let mut blocked = unpriced
                .range(*start..=*end)
                .filter(|(day, lines)| {
                    !stored.contains(*day)
                        && lines.iter().all(|l| blocks(l, **day) || rarely_priced(l))
                })
                .map(|(day, _)| *day);
            if let Some(first) = blocked.next() {
                let last = blocked.next_back().unwrap_or(first);
                found.push(((*line).to_owned(), first, last));
            }
        }
    }
    found.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    found
}

/// The gaps depend on which lines have a price, never on an amount: every rate is one, so a
/// foreign trade neither asks a provider nor fails for want of a rate.
struct NoAmounts;

#[async_trait::async_trait]
impl PriceRead for NoAmounts {
    async fn quotes(
        &self,
        _tickers: &BTreeSet<String>,
        _crypto_only: bool,
        _today: NaiveDate,
    ) -> HashMap<String, Quote> {
        HashMap::new()
    }

    async fn fx_rate_eur(&self, _currency: &str) -> Option<Decimal> {
        Some(Decimal::ONE)
    }
}
