//! BitcoinWalletAdapter over the Esplora API: a plain address, or an extended key (xpub, ypub,
//! zpub, or an output descriptor) whose BIP84 addresses are scanned on the external and change
//! chains until GAP_LIMIT consecutive unused ones.

use std::time::Duration;

use futures::future::join_all;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use rust_decimal::Decimal;
use serde::Deserialize;

use super::bitcoin_keys::{self, GAP_LIMIT, Xpub};
use super::rpc::{self, ErrorKind, WalletBalance, WalletError};
use crate::AppState;

const SATS_SCALE: u32 = 8;
/// Addresses of an extended key read at once.
const AT_ONCE: u32 = 4;
/// The wait before reading on one at a time, once the explorer refused calls made together.
const LIMIT_PAUSE: Duration = Duration::from_secs(1);

/// What a URI template encodes in one path segment.
const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// An address with history, and the explorer's confirmed totals for it.
#[derive(Clone, PartialEq, Eq)]
pub struct Used {
    pub address: String,
    pub tx_count: i64,
    funded_sats: i64,
    spent_sats: i64,
}

/// What one pass over the explorer found: the confirmed balance and the addresses with history.
pub struct Scan {
    pub sats: i64,
    pub used: Vec<Used>,
}

impl Scan {
    pub fn balances(&self) -> Vec<WalletBalance> {
        vec![WalletBalance::new(
            "BTC",
            Decimal::from_i128_with_scale(i128::from(self.sats), SATS_SCALE),
        )]
    }
}

pub async fn scan(state: &AppState, address: &str) -> Result<Scan, WalletError> {
    let mut used = Vec::new();
    let sats = if bitcoin_keys::is_extended_key(address) {
        // An invalid key is an error, never a 0 BTC balance.
        let xpub = bitcoin_keys::normalize_to_xpub(address)?;
        let root = bitcoin_keys::parse_xpub(&xpub)?;
        let mut total = 0i64;
        let mut at_once = AT_ONCE;
        for (chain, name) in [(0, "external"), (1, "change")] {
            let chain_key = bitcoin_keys::derive_child(&root, chain)?;
            total = total
                .checked_add(scan_chain(state, &chain_key, name, &mut at_once, &mut used).await?)
                .ok_or_else(balance_out_of_range)?;
        }
        tracing::info!("Bitcoin HD wallet balance read");
        total
    } else {
        let read = fetch_address(state, address.to_owned()).await?;
        let sats = balance(&read)?;
        if read.tx_count > 0 {
            used.push(read);
        }
        sats
    };
    Ok(Scan { sats, used })
}

fn balance_out_of_range() -> WalletError {
    WalletError::shape("Bitcoin balance out of range")
}

async fn scan_chain(
    state: &AppState,
    chain_key: &Xpub,
    name: &str,
    at_once: &mut u32,
    used: &mut Vec<Used>,
) -> Result<i64, WalletError> {
    let mut total = 0i64;
    let mut consecutive_unused = 0;
    let mut index = 0;
    while consecutive_unused < GAP_LIMIT {
        // Never past the address where reading one at a time would stop.
        let window = (*at_once).min(GAP_LIMIT - consecutive_unused);
        let mut reads = Vec::new();
        for next in index..index + window {
            let child = bitcoin_keys::derive_child(chain_key, next)?;
            let address = bitcoin_keys::to_p2wpkh_address(&child.pub_key);
            reads.push(fetch_address(state, address));
        }
        for read in join_all(reads).await {
            let read = match read {
                Err(e) if *at_once > 1 && e.kind == ErrorKind::RateLimit => {
                    tracing::warn!("Esplora limits calls: reading one address at a time");
                    *at_once = 1;
                    tokio::time::sleep(LIMIT_PAUSE).await;
                    break;
                }
                read => read?,
            };
            if read.tx_count > 0 {
                consecutive_unused = 0;
                total = total
                    .checked_add(balance(&read)?)
                    .ok_or_else(balance_out_of_range)?;
                used.push(read);
            } else {
                consecutive_unused += 1;
            }
            index += 1;
        }
    }
    tracing::info!(
        "Bitcoin {name} chain: scanned {index} addresses, {} with history",
        index - consecutive_unused
    );
    Ok(total)
}

pub(super) fn address_url(state: &AppState, address: &str) -> String {
    let base = state.config.sync_url("bitcoin").trim_end_matches('/');
    format!(
        "{base}/api/address/{}",
        utf8_percent_encode(address, PATH_SEGMENT)
    )
}

fn balance(read: &Used) -> Result<i64, WalletError> {
    read.funded_sats
        .checked_sub(read.spent_sats)
        .ok_or_else(balance_out_of_range)
}

/// `GET /address/{address}`.
#[derive(Deserialize)]
struct AddressAnswer {
    chain_stats: ChainStats,
}

#[derive(Deserialize)]
struct ChainStats {
    tx_count: i64,
    funded_txo_sum: i64,
    spent_txo_sum: i64,
}

async fn fetch_address(state: &AppState, address: String) -> Result<Used, WalletError> {
    let url = address_url(state, &address);
    let body = rpc::send(state.http.get(url).header("Accept", "application/json"))
        .await
        .map_err(|e| e.during("Esplora call failed"))?
        .ok_or_else(|| WalletError::shape("Esplora answered nothing"))?;
    let AddressAnswer { chain_stats: stats } = rpc::decode(body, "Esplora address")?;
    Ok(Used {
        tx_count: stats.tx_count,
        funded_sats: stats.funded_txo_sum,
        spent_sats: stats.spent_txo_sum,
        address,
    })
}
