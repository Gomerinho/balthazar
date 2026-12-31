//! A tracked Bitcoin wallet's confirmed on-chain movements, and the daily balance history they
//! draw. Best effort, after the balance sync committed: a failure writes nothing and is only
//! logged, without address, txid or amount.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use rust_decimal::Decimal;
use serde_json::Value;

use super::bitcoin::{self, Scan, Used};
use super::history::{self, Movement};
use super::rpc;
use crate::AppState;

/// Esplora's fixed page size for confirmed transactions.
const PAGE_SIZE: usize = 25;
const MAX_PAGES: usize = 200;
/// A page of large transactions exceeds the balance calls' cap.
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
/// The whole download: the member waits for it when adding or syncing the wallet.
const FETCH_BUDGET: Duration = Duration::from_secs(45);
/// A reorganisation can move a young transaction to another block, hence another day, and leave
/// every total as it was.
const SETTLED_AFTER: TimeDelta = TimeDelta::hours(6);
/// Transactions remembered over all wallets, at about 150 bytes each: 1.5 MB per 10,000.
const MAX_REMEMBERED: usize = 50_000;

/// One transaction as it moved the wallet as a whole.
struct BitcoinTx {
    txid: String,
    height: i64,
    mined: DateTime<Utc>,
    date: NaiveDate,
    net_sats: i64,
    /// Set only when the wallet paid it, i.e. spent one of its outputs.
    fee_sats: Option<i64>,
}

/// The last full read of each wallet that added up to its balance, so that a sync that finds the
/// same totals downloads nothing. In memory only: a restart reads again.
#[derive(Default)]
pub struct Remembered(Mutex<HashMap<i64, Read>>);

struct Read {
    used: Vec<Used>,
    movements: Arc<[BitcoinTx]>,
}

impl Remembered {
    fn reads(&self) -> MutexGuard<'_, HashMap<i64, Read>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The wallet's movements, if every address and its totals are those of the last full read.
    fn get(&self, wallet_id: i64, used: &[Used]) -> Option<Arc<[BitcoinTx]>> {
        let reads = self.reads();
        let read = reads.get(&wallet_id).filter(|r| r.used == used)?;
        Some(read.movements.clone())
    }

    fn keep(&self, wallet_id: i64, used: &[Used], movements: Arc<[BitcoinTx]>) {
        let mut reads = self.reads();
        reads.remove(&wallet_id);
        if movements.len() > MAX_REMEMBERED {
            return;
        }
        let held: usize = reads.values().map(|r| r.movements.len()).sum();
        if held + movements.len() > MAX_REMEMBERED {
            reads.clear();
        }
        let used = used.to_vec();
        reads.insert(wallet_id, Read { used, movements });
    }

    pub fn forget(&self, wallet_id: i64) {
        self.reads().remove(&wallet_id);
    }
}

pub async fn import(state: &AppState, wallet_id: i64, member_id: i64, scan: &Scan) {
    if let Err(reason) = run(state, wallet_id, member_id, scan).await {
        tracing::warn!("Bitcoin history import skipped for wallet {wallet_id}: {reason}");
    }
}

async fn run(state: &AppState, wallet_id: i64, member_id: i64, scan: &Scan) -> Result<(), String> {
    let remembered = &state.sync.wallets.bitcoin;
    let movements = if let Some(movements) = remembered.get(wallet_id, &scan.used) {
        movements
    } else {
        let (movements, settled) =
            tokio::time::timeout(FETCH_BUDGET, fetch_movements(state, &scan.used))
                .await
                .map_err(|_| "the explorer took too long".to_owned())??;
        let total = movements
            .iter()
            .try_fold(0i64, |sum, m| sum.checked_add(m.net_sats))
            .ok_or_else(out_of_range)?;
        if total != scan.sats {
            return Err("the transactions do not add up to the confirmed balance".into());
        }
        let movements: Arc<[BitcoinTx]> = movements.into();
        if settled {
            remembered.keep(wallet_id, &scan.used, movements.clone());
        }
        movements
    };
    let movements = movements
        .iter()
        .map(|tx| Movement {
            external_id: format!("btc_{}", tx.txid),
            date: tx.date,
            ticker: "BTC",
            quantity: btc(tx.net_sats),
            fee: tx.fee_sats.map(btc),
            network: "Bitcoin",
            fee_only: false,
            kind: None,
        })
        .collect();
    history::write(state, wallet_id, member_id, movements, true).await
}

fn btc(sats: i64) -> Decimal {
    Decimal::new(sats, 8)
}

fn out_of_range() -> String {
    "amount out of range".into()
}

fn malformed() -> String {
    "unreadable explorer transaction".into()
}

/// Every confirmed transaction of the addresses, each counted once over the whole set, and
/// whether the read may be remembered: each address listed as many as it counts, none young.
async fn fetch_movements(
    state: &AppState,
    used: &[Used],
) -> Result<(Vec<BitcoinTx>, bool), String> {
    let own: HashSet<String> = used.iter().map(|u| normalize(&u.address)).collect();
    let mut complete = true;
    let mut found: HashMap<String, BitcoinTx> = HashMap::new();
    for Used {
        address, tx_count, ..
    } in used
    {
        let mut listed = 0;
        let base = format!("{}/txs/chain", bitcoin::address_url(state, address));
        let mut url = base.clone();
        let mut pages = 0;
        loop {
            let request = state.http.get(&url).header("Accept", "application/json");
            let body = rpc::send_capped(request, MAX_PAGE_BYTES)
                .await
                .map_err(|e| format!("Esplora call failed - {}", e.0))?;
            let Some(Value::Array(rows)) = body else {
                return Err(malformed());
            };
            pages += 1;
            listed += i64::try_from(rows.len()).map_err(|_| malformed())?;
            let mut last = None;
            for row in &rows {
                let movement = movement(state, row, &own)?;
                last = Some(movement.txid.clone());
                found.insert(movement.txid.clone(), movement);
            }
            let Some(last) = last.filter(|_| rows.len() >= PAGE_SIZE) else {
                break;
            };
            if pages >= MAX_PAGES {
                return Err("too many transactions".into());
            }
            url = format!("{base}/{last}");
        }
        complete &= listed == *tx_count;
    }
    let mut movements: Vec<BitcoinTx> = found.into_values().collect();
    movements.sort_by(|a, b| a.height.cmp(&b.height).then_with(|| a.txid.cmp(&b.txid)));
    // Block times are not monotonic: a spend must never be dated before the coins it spends.
    let mut latest = NaiveDate::MIN;
    for movement in &mut movements {
        latest = latest.max(movement.date);
        movement.date = latest;
    }
    let young = state.clock.now() - SETTLED_AFTER;
    let settled = complete && movements.iter().all(|m| m.mined < young);
    Ok((movements, settled))
}

/// Bech32 addresses are case-insensitive, and the explorer answers in lower case.
fn normalize(address: &str) -> String {
    let lower = address.to_ascii_lowercase();
    if lower.starts_with("bc1") || lower.starts_with("tb1") {
        lower
    } else {
        address.to_owned()
    }
}

fn movement(state: &AppState, row: &Value, own: &HashSet<String>) -> Result<BitcoinTx, String> {
    let txid = row
        .get("txid")
        .and_then(Value::as_str)
        .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(malformed)?;
    let height = row
        .get("status")
        .and_then(|s| s.get("block_height"))
        .and_then(Value::as_i64)
        .ok_or_else(malformed)?;
    let time = row
        .get("status")
        .and_then(|s| s.get("block_time"))
        .and_then(Value::as_i64)
        .and_then(|t| DateTime::from_timestamp(t, 0))
        .ok_or_else(malformed)?;
    let list = |name: &str| {
        row.get(name)
            .and_then(Value::as_array)
            .ok_or_else(malformed)
    };
    // The value of an output paying one of the wallet's addresses; None for anyone else's.
    let own_value = |output: &Value| -> Result<Option<i64>, String> {
        let mine = output
            .get("scriptpubkey_address")
            .and_then(Value::as_str)
            .is_some_and(|a| own.contains(&normalize(a)));
        if !mine {
            return Ok(None);
        }
        let value = output.get("value").and_then(Value::as_i64);
        value.filter(|v| *v >= 0).map(Some).ok_or_else(malformed)
    };
    let mut net = 0i64;
    let mut spent = false;
    for input in list("vin")? {
        // A coinbase input spends nothing.
        let Some(prevout) = input.get("prevout").filter(|p| !p.is_null()) else {
            continue;
        };
        if let Some(value) = own_value(prevout)? {
            spent = true;
            net = net.checked_sub(value).ok_or_else(out_of_range)?;
        }
    }
    for output in list("vout")? {
        if let Some(value) = own_value(output)? {
            net = net.checked_add(value).ok_or_else(out_of_range)?;
        }
    }
    Ok(BitcoinTx {
        txid: txid.to_owned(),
        height,
        mined: time,
        date: time.with_timezone(&state.clock.zone()).date_naive(),
        net_sats: net,
        fee_sats: row.get("fee").and_then(Value::as_i64).filter(|_| spent),
    })
}
