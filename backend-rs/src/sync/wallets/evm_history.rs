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
use serde_json::{Value, json};

use super::evm::{self, Erc20Token, EvmNetwork, NETWORKS};
use super::history::{self, Movement};
use super::rpc;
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
) -> Result<(), String> {
    let Some((address, rows)) = history::stored(app, wallet_id, member_id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(());
    };
    if !evm::is_evm_address(&address) {
        return Err("malformed address".into());
    }
    let mut movements = Vec::new();
    for name in evm::HISTORY_NETWORKS {
        let net = NETWORKS
            .iter()
            .find(|n| n.display_name == name)
            .ok_or("unknown network")?;
        let url_key = format!("evm-{}-history", name.to_lowercase());
        let node = Node {
            state: app,
            net,
            url: app.config.sync_url(&url_key),
            address: &address,
        };
        movements.extend(
            node.movements(&rows)
                .await
                .map_err(|e| format!("{name}: {e}"))?,
        );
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

fn number(value: Option<&Value>) -> Result<i128, String> {
    let text = value.and_then(Value::as_str).ok_or("missing quantity")?;
    evm::parse_hex(text, "history")
        .ok()
        .filter(|n| *n >= 0)
        .ok_or_else(|| "unreadable quantity".into())
}

/// The amount a token read answers. Before its contract exists it answers "0x": nothing held.
fn held_in(value: &Value) -> Result<i128, String> {
    match value.as_str().map(evm::first_word) {
        Some("0x") => Ok(0),
        Some(word) => number(Some(&Value::from(word))),
        None => Err("missing quantity".into()),
    }
}

fn unsigned(value: Option<&Value>) -> Result<u64, String> {
    u64::try_from(number(value)?).map_err(|_| "quantity out of range".into())
}

fn units(raw: i128, decimals: u32) -> Result<Decimal, String> {
    Decimal::try_from_i128_with_scale(raw, decimals).map_err(|_| "amount out of range".into())
}

impl Node<'_> {
    /// The answers to the calls, in order. A failed call is retried, never read as zero.
    async fn batch(&self, calls: &[(&str, Value)]) -> Result<Vec<Value>, String> {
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
                    for mut item in items {
                        let id = item
                            .get("id")
                            .and_then(Value::as_u64)
                            .and_then(|id| usize::try_from(id).ok());
                        let failed = item.get("error").is_some_and(|e| !e.is_null());
                        let result = item.get_mut("result").map(Value::take);
                        if let (Some(id), Some(result), false) = (id, result, failed)
                            && let Some(slot) = answers.get_mut(id)
                            && !result.is_null()
                        {
                            *slot = Some(result);
                        }
                    }
                    "a call of the batch failed".to_owned()
                }
                Ok(_) => "the answer is not a batch".to_owned(),
                Err(e) => e.0,
            };
            if answers.iter().all(Option::is_some) {
                return Ok(answers.into_iter().flatten().collect());
            }
            if attempt >= MAX_RETRIES {
                return Err(format!("RPC failed - {failure}"));
            }
            tokio::time::sleep(RETRY_BACKOFF * 2u32.pow(attempt)).await;
            attempt += 1;
        }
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

    async fn states(&self, blocks: &[u64]) -> Result<Vec<State>, String> {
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
        answers
            .concat()
            .chunks(width)
            .map(|answer| {
                let mut reads = answer[2..].iter();
                let mut tokens = Vec::with_capacity(self.net.tokens.len());
                for token in self.net.tokens {
                    let mut held = 0i128;
                    for value in reads.by_ref().take(token.reads().count()) {
                        held = held
                            .checked_add(held_in(value)?)
                            .ok_or("amount out of range")?;
                    }
                    tokens.push(held);
                }
                Ok(State {
                    wei: number(answer.first())?,
                    nonce: unsigned(answer.get(1))?,
                    tokens,
                })
            })
            .collect()
    }

    /// Every block in (low, high] where the state changes, breadth first.
    async fn changes(&self, low: (u64, State), high: (u64, State)) -> Result<Vec<Change>, String> {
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
                return Err("too many movements".into());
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
    fn holdings(&self, state: &State) -> Result<Vec<(&'static str, Decimal)>, String> {
        let mut all = vec![("ETH", units(state.wei, NATIVE_DECIMALS)?)];
        for (token, raw) in self.net.tokens.iter().zip(&state.tokens) {
            all.push((token.symbol, units(*raw, token.decimals)?));
        }
        Ok(all)
    }

    /// The network's movements since its genesis. The stored ones are reused when they still add
    /// up to the state at their last block, so only the blocks after it are searched.
    async fn movements(&self, rows: &[Transaction]) -> Result<Vec<Movement>, String> {
        let head = self.batch(&[("eth_blockNumber", json!([]))]).await?;
        let upper = unsigned(head.first())?.saturating_sub(CONFIRMATIONS);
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
    ) -> Result<Option<Vec<Movement>>, String> {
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
    async fn moved(&self, change: &Change) -> Result<Vec<Movement>, String> {
        let signed = change.after.nonce > change.before.nonce;
        let answer = self
            .batch(&[("eth_getBlockByNumber", json!([hex(change.block), signed]))])
            .await?;
        let block = answer.first().ok_or("missing block")?;
        let time = i64::try_from(number(block.get("timestamp"))?)
            .ok()
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .ok_or("unreadable block time")?;
        let date: NaiveDate = time.with_timezone(&self.state.clock.zone()).date_naive();
        let fee = if signed { self.fees(block).await? } else { 0 };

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
    async fn fees(&self, block: &Value) -> Result<i128, String> {
        let calls: Vec<(&str, Value)> = block
            .get("transactions")
            .and_then(Value::as_array)
            .ok_or("block without transactions")?
            .iter()
            .filter(|tx| {
                tx.get("from")
                    .and_then(Value::as_str)
                    .is_some_and(|from| from.eq_ignore_ascii_case(self.address))
            })
            .map(|tx| ("eth_getTransactionReceipt", json!([tx.get("hash")])))
            .collect();
        let mut total = 0i128;
        for chunk in calls.chunks(BATCH) {
            for receipt in self.batch(chunk).await? {
                let optional = |name: &str| match receipt.get(name) {
                    None | Some(Value::Null) => Ok(0),
                    value => number(value),
                };
                let fee = number(receipt.get("gasUsed"))?
                    .checked_mul(number(receipt.get("effectiveGasPrice"))?)
                    .and_then(|gas| gas.checked_add(optional("l1Fee").ok()?))
                    .and_then(|fee| {
                        let blob = optional("blobGasUsed").ok()?;
                        fee.checked_add(blob.checked_mul(optional("blobGasPrice").ok()?)?)
                    })
                    .ok_or("unreadable fee")?;
                total = total.checked_add(fee).ok_or("unreadable fee")?;
            }
        }
        Ok(total)
    }
}
