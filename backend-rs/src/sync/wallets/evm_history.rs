//! An EVM wallet's past on Ethereum and Base, read from archive JSON-RPC nodes: the wallet's
//! state (native balance, nonce, curated token balances) is bisected over the blocks to find
//! every block where it changed. No explorer is involved, so the movements add up to the state
//! by construction.
//!
//! Limit: a range whose two ends are equal is not split, so an amount that came in and went out
//! again between two probes, without the wallet signing anything, is not seen.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use chrono::{DateTime, NaiveDate};
use futures::{StreamExt, TryStreamExt, stream};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};

use super::evm::{self, Erc20Token, EvmNetwork, Held, NETWORKS, Quantity};
use super::history::{self, Movement};
use super::rpc::{self, WalletError};
use crate::AppState;
use crate::ledger::model::Transaction;

/// Sub-requests per HTTP call, and HTTP calls in flight.
const BATCH: usize = 20;
const IN_FLIGHT: usize = 3;
const MAX_RETRIES: u32 = 5;
const RETRY_BACKOFF: Duration = Duration::from_millis(250);
/// A full block of transactions.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Blocks kept behind the head, out of reach of a reorganisation.
const CONFIRMATIONS: u64 = 5;
/// More changing blocks than this and the wallet is not a personal one.
const MAX_CHANGES: usize = 5_000;
const NATIVE_DECIMALS: u32 = 18;

#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    wei: i128,
    nonce: u64,
    tokens: Vec<i128>,
}

/// A block where the state differs from the block before.
struct Change {
    block: u64,
    before: State,
    after: State,
}

struct Node<'a> {
    state: &'a AppState,
    net: &'static EvmNetwork,
    url: &'a str,
    address: &'a str,
}

pub async fn import(
    app: &AppState,
    wallet_id: i64,
    member_id: i64,
    covered: bool,
) -> Result<(), WalletError> {
    let Some((address, rows)) = history::stored(app, wallet_id, member_id).await? else {
        return Ok(());
    };
    if !evm::is_evm_address(&address) {
        return Err(WalletError::address("malformed address"));
    }
    let mut movements = Vec::new();
    for name in evm::HISTORY_NETWORKS {
        let net = NETWORKS
            .iter()
            .find(|n| n.display_name == name)
            .expect("a history network is one of NETWORKS");
        let url_key = format!("evm-{}-history", name.to_lowercase());
        let node = Node {
            state: app,
            net,
            url: app.config.sync_url(&url_key),
            address: &address,
        };
        movements.extend(node.movements(&rows).await.map_err(|e| e.during(name))?);
    }
    if !covered {
        tracing::info!(
            "Wallet {wallet_id}: past days not drawn, a network without history holds funds or a \
             token could not be read"
        );
    }
    history::write(app, wallet_id, member_id, movements, covered).await
}

fn hex(value: u64) -> String {
    format!("0x{value:x}")
}

/// The part of `eth_getBlockByNumber` every read needs.
#[derive(Deserialize)]
struct BlockTime {
    timestamp: Quantity,
}

/// The same block, asked with its transactions in full.
#[derive(Deserialize)]
struct BlockTransactions {
    transactions: Vec<SentTransaction>,
}

#[derive(Deserialize)]
struct SentTransaction {
    from: String,
    hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    gas_used: Quantity,
    effective_gas_price: Quantity,
    /// On Base only.
    l1_fee: Option<Quantity>,
    /// On a transaction that carries blobs only.
    blob_gas_used: Option<Quantity>,
    blob_gas_price: Option<Quantity>,
}

impl Receipt {
    /// In wei, None past what an i128 holds.
    fn fee(&self) -> Option<i128> {
        let optional = |quantity: Option<Quantity>| quantity.map_or(0, |q| q.0);
        let gas = self.gas_used.0.checked_mul(self.effective_gas_price.0)?;
        let blob = optional(self.blob_gas_used).checked_mul(optional(self.blob_gas_price))?;
        gas.checked_add(optional(self.l1_fee))?.checked_add(blob)
    }
}

fn unsigned(value: Value, what: &str) -> Result<u64, WalletError> {
    let Quantity(number) = rpc::decode(value, what)?;
    u64::try_from(number).map_err(|_| WalletError::shape(format!("{what}: out of range")))
}

fn out_of_range() -> WalletError {
    WalletError::shape("amount out of range")
}

fn units(raw: i128, decimals: u32) -> Result<Decimal, WalletError> {
    Decimal::try_from_i128_with_scale(raw, decimals).map_err(|_| out_of_range())
}

impl Node<'_> {
    /// The answers to the calls, in order. A failed call is retried, never read as zero.
    async fn batch(&self, calls: &[(&str, Value)]) -> Result<Vec<Value>, WalletError> {
        let mut answers: Vec<Option<Value>> = vec![None; calls.len()];
        let mut attempt = 0;
        loop {
            let request: Vec<Value> = calls
                .iter()
                .enumerate()
                .filter(|(i, _)| answers[*i].is_none())
                .map(|(i, (method, params))| {
                    json!({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
                })
                .collect();
            let request = self.state.http.post(self.url).json(&request);
            let failure = match rpc::send_capped(request, MAX_BODY_BYTES).await {
                Ok(Some(Value::Array(items))) => {
                    let mut failure = WalletError::shape("a call of the batch has no answer");
                    for item in items {
                        let id = item
                            .get("id")
                            .and_then(Value::as_u64)
                            .and_then(|id| usize::try_from(id).ok());
                        match rpc::result_of(Some(item)) {
                            Ok(Value::Null) => {}
                            Ok(result) => {
                                if let Some(slot) = id.and_then(|id| answers.get_mut(id)) {
                                    *slot = Some(result);
                                }
                            }
                            Err(e) => failure = e,
                        }
                    }
                    failure
                }
                // A node that refuses the whole batch answers one error.
                Ok(body) => rpc::result_of(body)
                    .err()
                    .unwrap_or_else(|| WalletError::shape("the answer is not a batch")),
                Err(e) => e,
            };
            if answers.iter().all(Option::is_some) {
                return Ok(answers.into_iter().flatten().collect());
            }
            if attempt >= MAX_RETRIES {
                return Err(failure.during("RPC failed"));
            }
            tokio::time::sleep(RETRY_BACKOFF * 2u32.pow(attempt)).await;
            attempt += 1;
        }
    }

    async fn one(&self, method: &str, params: Value) -> Result<Value, WalletError> {
        let answers = self.batch(&[(method, params)]).await?;
        let first = answers.into_iter().next();
        first.ok_or_else(|| WalletError::shape("an answer is missing"))
    }

    fn state_calls(&self, block: u64) -> Vec<(&'static str, Value)> {
        let at = hex(block);
        let mut calls = vec![
            ("eth_getBalance", json!([self.address, at])),
            ("eth_getTransactionCount", json!([self.address, at])),
        ];
        for (contract, selector) in self.net.tokens.iter().flat_map(Erc20Token::reads) {
            let data = evm::call_data(selector, self.address);
            calls.push(("eth_call", json!([{"to": contract, "data": data}, at])));
        }
        calls
    }

    async fn states(&self, blocks: &[u64]) -> Result<Vec<State>, WalletError> {
        let width = 2 + self.net.tokens.iter().flat_map(Erc20Token::reads).count();
        let batches: Vec<Vec<(&str, Value)>> = blocks
            .chunks(BATCH / width)
            .map(|chunk| chunk.iter().flat_map(|b| self.state_calls(*b)).collect())
            .collect();
        // Built first: a borrowing closure inside the stream leaves the future not `Send`.
        let mut calls = Vec::with_capacity(batches.len());
        for batch in &batches {
            calls.push(self.batch(batch));
        }
        let answers: Vec<Vec<Value>> = stream::iter(calls)
            .buffered(IN_FLIGHT)
            .try_collect()
            .await?;
        let mut answers = answers.into_iter().flatten();
        let mut next = || {
            answers
                .next()
                .ok_or_else(|| WalletError::shape("an answer is missing"))
        };
        let mut states = Vec::with_capacity(blocks.len());
        for _ in blocks {
            let Quantity(wei) = rpc::decode(next()?, "eth_getBalance")?;
            let nonce = unsigned(next()?, "eth_getTransactionCount")?;
            let mut tokens = Vec::with_capacity(self.net.tokens.len());
            for token in self.net.tokens {
                let mut held = 0i128;
                for _ in token.reads() {
                    let Held(read) = rpc::decode(next()?, "eth_call")?;
                    held = held.checked_add(read).ok_or_else(out_of_range)?;
                }
                tokens.push(held);
            }
            states.push(State { wei, nonce, tokens });
        }
        Ok(states)
    }

    /// Every block in (low, high] where the state changes, breadth first.
    async fn changes(
        &self,
        low: (u64, State),
        high: (u64, State),
    ) -> Result<Vec<Change>, WalletError> {
        let mut found = Vec::new();
        let mut ranges = vec![(low, high)];
        while !ranges.is_empty() {
            let mut open = Vec::new();
            for (low, high) in ranges.drain(..) {
                if low.1 == high.1 {
                    continue;
                }
                if high.0 - low.0 == 1 {
                    found.push(Change {
                        block: high.0,
                        before: low.1,
                        after: high.1,
                    });
                } else {
                    open.push((low, high));
                }
            }
            if found.len() + open.len() > MAX_CHANGES {
                return Err(WalletError::incomplete("too many movements"));
            }
            let middles: Vec<u64> = open.iter().map(|(l, h)| l.0 + (h.0 - l.0) / 2).collect();
            let states = self.states(&middles).await?;
            for ((low, high), middle) in open.into_iter().zip(middles.into_iter().zip(states)) {
                ranges.push((low, middle.clone()));
                ranges.push((middle, high));
            }
        }
        found.sort_by_key(|c| c.block);
        Ok(found)
    }

    fn zero(&self) -> State {
        State {
            wei: 0,
            nonce: 0,
            tokens: vec![0; self.net.tokens.len()],
        }
    }

    /// The state's holdings by asset, the native one first.
    fn holdings(&self, state: &State) -> Result<Vec<(&'static str, Decimal)>, WalletError> {
        let mut all = vec![("ETH", units(state.wei, NATIVE_DECIMALS)?)];
        for (token, raw) in self.net.tokens.iter().zip(&state.tokens) {
            all.push((token.symbol, units(*raw, token.decimals)?));
        }
        Ok(all)
    }

    /// The network's movements since its genesis. The stored ones are reused when they still add
    /// up to the state at their last block, so only the blocks after it are searched.
    async fn movements(&self, rows: &[Transaction]) -> Result<Vec<Movement>, WalletError> {
        let head = self.one("eth_blockNumber", json!([])).await?;
        let upper = unsigned(head, "eth_blockNumber")?.saturating_sub(CONFIRMATIONS);
        let prefix = format!("evm_{}_", self.net.display_name.to_lowercase());
        let stored: Vec<(u64, &Transaction)> = rows
            .iter()
            .filter_map(|row| {
                let rest = row.external_id.as_deref()?.strip_prefix(&prefix)?;
                Some((rest.split('_').next()?.parse().ok()?, row))
            })
            .collect();

        let mut movements = Vec::new();
        let mut low = (0, self.zero());
        if let Some(last) = stored.iter().map(|(block, _)| *block).max() {
            let state = self.states(&[last]).await?.remove(0);
            if let Some(known) = self.reconciled(&stored, &state)? {
                movements = known;
                low = (last, state);
            }
        }
        if upper <= low.0 {
            return Ok(movements);
        }
        let state = self.states(&[upper]).await?.remove(0);
        let changes = self.changes(low, (upper, state)).await?;
        let mut reads = Vec::with_capacity(changes.len());
        for change in &changes {
            reads.push(self.moved(change));
        }
        let found: Vec<Vec<Movement>> = stream::iter(reads)
            .buffered(IN_FLIGHT)
            .try_collect()
            .await?;
        movements.extend(found.into_iter().flatten());
        Ok(movements)
    }

    /// The stored movements, when their sum is each asset's balance in `state`, give or take
    /// what rounding each quantity to its column can lose.
    fn reconciled(
        &self,
        stored: &[(u64, &Transaction)],
        state: &State,
    ) -> Result<Option<Vec<Movement>>, WalletError> {
        let mut sums: BTreeMap<&str, (Decimal, i64)> = BTreeMap::new();
        let mut movements = Vec::new();
        let holdings = self.holdings(state)?;
        for (_, row) in stored {
            let asset = holdings
                .iter()
                .find(|(ticker, _)| row.ticker.as_deref() == Some(*ticker));
            let (Some((ticker, _)), Some(quantity), Some(external_id)) = (
                asset,
                history::stored_quantity(row),
                row.external_id.clone(),
            ) else {
                return Ok(None);
            };
            let sum = sums.entry(ticker).or_default();
            sum.0 += quantity;
            sum.1 += 1;
            movements.push(Movement {
                external_id,
                date: row.date,
                ticker,
                quantity,
                fee: None,
                network: self.net.display_name,
                fee_only: false,
                kind: Some(history::kind_of(quantity)),
            });
        }
        let explained = holdings.iter().all(|(ticker, balance)| {
            let (sum, count) = sums.get(ticker).copied().unwrap_or_default();
            (sum - balance).abs() <= Decimal::new(count, history::QUANTITY_SCALE)
        });
        Ok(explained.then_some(movements))
    }

    /// One movement per asset that changed in the block.
    async fn moved(&self, change: &Change) -> Result<Vec<Movement>, WalletError> {
        let signed = change.after.nonce > change.before.nonce;
        let block = self
            .one("eth_getBlockByNumber", json!([hex(change.block), signed]))
            .await?;
        let fee = if signed {
            self.fees(rpc::decode(block.clone(), "block transactions")?)
                .await?
        } else {
            0
        };
        let BlockTime { timestamp } = rpc::decode(block, "block")?;
        let time = i64::try_from(timestamp.0)
            .ok()
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .ok_or_else(|| WalletError::shape("unreadable block time"))?;
        let date: NaiveDate = time.with_timezone(&self.state.clock.zone()).date_naive();

        let mut movements = Vec::new();
        let assets: HashMap<&str, Decimal> = self.holdings(&change.before)?.into_iter().collect();
        for (ticker, after) in self.holdings(&change.after)? {
            let quantity = after - assets.get(ticker).copied().unwrap_or_default();
            if quantity.is_zero() {
                continue;
            }
            let fee = (ticker == "ETH" && fee > 0)
                .then(|| units(fee, NATIVE_DECIMALS))
                .transpose()?;
            movements.push(Movement {
                external_id: format!(
                    "evm_{}_{}_{ticker}",
                    self.net.display_name.to_lowercase(),
                    change.block
                ),
                date,
                ticker,
                quantity,
                fee,
                network: self.net.display_name,
                fee_only: fee.is_some_and(|fee| quantity == -fee),
                kind: Some(history::kind_of(quantity)),
            });
        }
        Ok(movements)
    }

    /// The fees, in wei, of the block's transactions the wallet sent, L1 data fee included.
    async fn fees(&self, block: BlockTransactions) -> Result<i128, WalletError> {
        let sent = block.transactions.iter();
        let calls: Vec<(&str, Value)> = sent
            .filter(|tx| tx.from.eq_ignore_ascii_case(self.address))
            .map(|tx| ("eth_getTransactionReceipt", json!([tx.hash])))
            .collect();
        let mut total = 0i128;
        for chunk in calls.chunks(BATCH) {
            for receipt in self.batch(chunk).await? {
                let receipt: Receipt = rpc::decode(receipt, "receipt")?;
                total = receipt
                    .fee()
                    .and_then(|fee| total.checked_add(fee))
                    .ok_or_else(out_of_range)?;
            }
        }
        Ok(total)
    }
}
