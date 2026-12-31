//! A tracked Bitcoin wallet's confirmed on-chain movements, and the daily balance history they
//! draw. Best effort, after the balance sync committed: a failure writes nothing and is only
//! logged, without address, txid or amount.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use super::bitcoin::{self, Scan, Used};
use super::history::{self, Movement};
use super::rpc::{self, ErrorKind, WalletError};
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

async fn run(
    state: &AppState,
    wallet_id: i64,
    member_id: i64,
    scan: &Scan,
) -> Result<(), WalletError> {
    let remembered = &state.sync.wallets.bitcoin;
    let movements = if let Some(movements) = remembered.get(wallet_id, &scan.used) {
        movements
    } else {
        let (movements, settled) =
            tokio::time::timeout(FETCH_BUDGET, fetch_movements(state, &scan.used))
                .await
                .map_err(|_| {
                    WalletError::new(ErrorKind::Network, "the explorer took too long")
                })??;
        let total = movements
            .iter()
            .try_fold(0i64, |sum, m| sum.checked_add(m.net_sats))
            .ok_or_else(out_of_range)?;
        if total != scan.sats {
            return Err(WalletError::incomplete(
                "the transactions do not add up to the confirmed balance",
            ));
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

fn out_of_range() -> WalletError {
    WalletError::shape("amount out of range")
}

fn malformed() -> WalletError {
    WalletError::shape("unreadable explorer transaction")
}

/// Every confirmed transaction of the addresses, each counted once over the whole set, and
/// whether the read may be remembered: each address listed as many as it counts, none young.
async fn fetch_movements(
    state: &AppState,
    used: &[Used],
) -> Result<(Vec<BitcoinTx>, bool), WalletError> {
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
                .map_err(|e| e.during("Esplora call failed"))?
                .ok_or_else(|| WalletError::shape("Esplora answered nothing"))?;
            let rows: Vec<TxAnswer> = rpc::decode(body, "Esplora transactions")?;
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
                return Err(WalletError::incomplete("too many transactions"));
            }
            url = format!("{base}/{last}");
        }
        if listed < *tx_count {
            return Err(WalletError::incomplete(
                "the explorer lists fewer transactions than it counts",
            ));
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

/// One transaction of `GET /address/{address}/txs/chain`.
#[derive(Deserialize)]
struct TxAnswer {
    txid: String,
    fee: i64,
    status: BlockStatus,
    vin: Vec<Input>,
    vout: Vec<Output>,
}

#[derive(Deserialize)]
struct BlockStatus {
    block_height: i64,
    block_time: i64,
}

#[derive(Deserialize)]
struct Input {
    /// A coinbase input spends nothing.
    is_coinbase: bool,
    prevout: Option<Output>,
}

#[derive(Deserialize)]
struct Output {
    /// Absent when the script pays no address.
    scriptpubkey_address: Option<String>,
    value: i64,
}

impl Output {
    /// The value when it pays one of the wallet's addresses; None for anyone else's.
    fn own_value(&self, own: &HashSet<String>) -> Result<Option<i64>, WalletError> {
        let address = self.scriptpubkey_address.as_deref();
        if !address.is_some_and(|a| own.contains(&normalize(a))) {
            return Ok(None);
        }
        if self.value < 0 {
            return Err(malformed());
        }
        Ok(Some(self.value))
    }
}

fn movement(
    state: &AppState,
    row: &TxAnswer,
    own: &HashSet<String>,
) -> Result<BitcoinTx, WalletError> {
    let txid = &row.txid;
    if txid.len() != 64 || !txid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(malformed());
    }
    let time = DateTime::from_timestamp(row.status.block_time, 0).ok_or_else(malformed)?;
    let mut net = 0i64;
    let mut spent = false;
    let mut received = false;
    for input in row.vin.iter().filter(|input| !input.is_coinbase) {
        let prevout = input.prevout.as_ref().ok_or_else(malformed)?;
        if let Some(value) = prevout.own_value(own)? {
            spent = true;
            net = net.checked_sub(value).ok_or_else(out_of_range)?;
        }
    }
    for output in &row.vout {
        if let Some(value) = output.own_value(own)? {
            received = true;
            net = net.checked_add(value).ok_or_else(out_of_range)?;
        }
    }
    // Listed for one of the wallet's addresses, so it names one. In an emptied wallet, movements of
    // zero would add up to the balance and take back the stored rows.
    if !spent && !received {
        return Err(malformed());
    }
    Ok(BitcoinTx {
        txid: txid.clone(),
        height: row.status.block_height,
        mined: time,
        date: time.with_timezone(&state.clock.zone()).date_naive(),
        net_sats: net,
        fee_sats: spent.then_some(row.fee),
    })
}
