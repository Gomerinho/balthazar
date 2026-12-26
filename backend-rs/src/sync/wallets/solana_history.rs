//! A Solana wallet's past: every finalized transaction of the address and of its token accounts
//! (closed ones are found in the token balances of the wallet's own transactions), netted per
//! asset. The movements must add up to the current balances, or nothing is written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::history::{self, Movement};
use super::rpc;
use super::solana::{self, SPL_TOKEN_PROGRAM_ID};
use crate::AppState;
use crate::ledger::model::Transaction;

const PAGE: usize = 1_000;
const MAX_PAGES: usize = 20;
/// The public node allows about 40 requests of a method per 10 seconds.
const PACE: Duration = Duration::from_millis(260);
const MAX_RETRIES: u32 = 5;
const RETRY_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// What one transaction did to the wallet.
#[derive(Clone)]
struct Effect {
    signature: String,
    slot: u64,
    date: NaiveDate,
    nets: BTreeMap<&'static str, Decimal>,
    /// In SOL, when the wallet paid it.
    fee: Option<Decimal>,
    /// The wallet's token accounts the transaction names.
    token_accounts: Vec<String>,
}

struct Wallet<'a> {
    state: &'a AppState,
    address: String,
}

pub async fn import(app: &AppState, wallet_id: i64, member_id: i64) -> Result<(), String> {
    let Some((address, rows)) = history::stored(app, wallet_id, member_id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(());
    };
    let wallet = Wallet {
        state: app,
        address,
    };
    let movements = wallet.movements(&rows).await?;
    history::write(app, wallet_id, member_id, movements, true).await
}

fn lamports(raw: i128) -> Result<Decimal, String> {
    Decimal::try_from_i128_with_scale(raw, 9).map_err(|_| "amount out of range".into())
}

fn integer(value: Option<&Value>) -> Result<i128, String> {
    match value {
        Some(Value::Number(n)) => n.to_string().parse().ok(),
        Some(Value::String(s)) => s.parse().ok(),
        _ => None,
    }
    .ok_or_else(|| "unreadable amount".into())
}

fn token_amount(amount: Option<&Value>) -> Result<Decimal, String> {
    let raw = integer(amount.and_then(|a| a.get("amount")))?;
    let decimals = amount
        .and_then(|a| a.get("decimals"))
        .and_then(Value::as_u64)
        .and_then(|d| u32::try_from(d).ok())
        .ok_or("unreadable amount")?;
    Decimal::try_from_i128_with_scale(raw, decimals).map_err(|_| "amount out of range".into())
}

impl Wallet<'_> {
    /// One paced call, retried with a growing wait; a missing result is a failure.
    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let url = self.state.config.sync_url("solana");
        let mut attempt = 0;
        loop {
            tokio::time::sleep(PACE).await;
            let sent = rpc::post_json(self.state, url, &request);
            let failure = match rpc::send_capped(sent, MAX_BODY_BYTES).await {
                Ok(Some(mut body)) if body.get("error").is_none_or(Value::is_null) => {
                    match body.get_mut("result") {
                        Some(result) => return Ok(result.take()),
                        None => "no result".to_owned(),
                    }
                }
                Ok(_) => "RPC error".to_owned(),
                Err(e) => e.0,
            };
            if attempt >= MAX_RETRIES {
                return Err(format!("{method} failed - {failure}"));
            }
            tokio::time::sleep(RETRY_BACKOFF * 2u32.pow(attempt)).await;
            attempt += 1;
        }
    }

    /// The current balances by asset, and the open token accounts of the known mints.
    async fn balances(&self) -> Result<(BTreeMap<&'static str, Decimal>, Vec<String>), String> {
        let sol = self.call("getBalance", json!([self.address])).await?;
        let mut balances = BTreeMap::from([("SOL", lamports(integer(sol.get("value"))?)?)]);
        let tokens = self
            .call(
                "getTokenAccountsByOwner",
                json!([self.address, {"programId": SPL_TOKEN_PROGRAM_ID}, {"encoding": "jsonParsed"}]),
            )
            .await?;
        let mut accounts = Vec::new();
        for account in tokens
            .get("value")
            .and_then(Value::as_array)
            .ok_or("unreadable token accounts")?
        {
            let info = account.pointer("/account/data/parsed/info");
            let mint = info.and_then(|i| i.get("mint")).and_then(Value::as_str);
            let Some(symbol) = mint.and_then(solana::known_mint) else {
                continue;
            };
            let pubkey = account
                .get("pubkey")
                .and_then(Value::as_str)
                .ok_or("unreadable token accounts")?;
            accounts.push(pubkey.to_owned());
            *balances.entry(symbol).or_default() +=
                token_amount(info.and_then(|i| i.get("tokenAmount")))?;
        }
        Ok((balances, accounts))
    }

    async fn signatures(&self, account: &str) -> Result<Vec<String>, String> {
        let mut all: Vec<String> = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut options = json!({"limit": PAGE});
            if let Some(last) = all.last() {
                options["before"] = json!(last);
            }
            let page = self
                .call("getSignaturesForAddress", json!([account, options]))
                .await?;
            let page = page.as_array().ok_or("unreadable signatures")?;
            for entry in page {
                let signature = entry
                    .get("signature")
                    .and_then(Value::as_str)
                    .filter(|s| s.len() <= 90 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                    .ok_or("unreadable signatures")?;
                all.push(signature.to_owned());
            }
            if page.len() < PAGE {
                return Ok(all);
            }
        }
        Err("too many transactions".into())
    }

    async fn effect(
        &self,
        signature: &str,
        token_accounts: &BTreeSet<String>,
    ) -> Result<Effect, String> {
        let tx = self
            .call(
                "getTransaction",
                json!([signature, {"encoding": "jsonParsed", "maxSupportedTransactionVersion": 0}]),
            )
            .await?;
        let incomplete = || "a transaction is missing".to_owned();
        let meta = tx
            .get("meta")
            .filter(|m| m.is_object())
            .ok_or_else(incomplete)?;
        let time = tx
            .get("blockTime")
            .and_then(Value::as_i64)
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .ok_or_else(incomplete)?;
        let slot = tx
            .get("slot")
            .and_then(Value::as_u64)
            .ok_or_else(incomplete)?;
        let keys: Vec<&str> = tx
            .pointer("/transaction/message/accountKeys")
            .and_then(Value::as_array)
            .ok_or_else(incomplete)?
            .iter()
            .map(|k| k.get("pubkey").unwrap_or(k).as_str().unwrap_or(""))
            .collect();

        let mut nets: BTreeMap<&'static str, Decimal> = BTreeMap::new();
        if let Some(index) = keys.iter().position(|k| *k == self.address) {
            let at = |name: &str| integer(meta.get(name).and_then(|b| b.get(index)));
            nets.insert("SOL", lamports(at("postBalances")? - at("preBalances")?)?);
        }
        let mut named = Vec::new();
        for (name, sign) in [
            ("preTokenBalances", -Decimal::ONE),
            ("postTokenBalances", Decimal::ONE),
        ] {
            let entries = meta.get(name).and_then(Value::as_array);
            for entry in entries.into_iter().flatten() {
                let Some(symbol) = entry
                    .get("mint")
                    .and_then(Value::as_str)
                    .and_then(solana::known_mint)
                else {
                    continue;
                };
                let key = entry
                    .get("accountIndex")
                    .and_then(Value::as_u64)
                    .and_then(|i| keys.get(i as usize).copied());
                let own = match entry.get("owner").and_then(Value::as_str) {
                    Some(owner) => owner == self.address,
                    None => key.is_some_and(|k| token_accounts.contains(k)),
                };
                if own {
                    named.extend(key.map(str::to_owned));
                    *nets.entry(symbol).or_default() +=
                        sign * token_amount(entry.get("uiTokenAmount"))?;
                }
            }
        }
        let fee = if keys.first() == Some(&self.address.as_str()) {
            Some(lamports(integer(meta.get("fee"))?)?)
        } else {
            None
        };
        Ok(Effect {
            signature: signature.to_owned(),
            slot,
            date: time.with_timezone(&self.state.clock.zone()).date_naive(),
            nets,
            fee,
            token_accounts: named,
        })
    }

    /// Reads every transaction not in `skip`, following the token accounts they name.
    async fn effects(
        &self,
        open: &[String],
        skip: &HashSet<&str>,
        read: &mut HashMap<String, Effect>,
    ) -> Result<(), String> {
        let mut queue = vec![self.address.clone()];
        queue.extend(open.iter().cloned());
        let mut token_accounts: BTreeSet<String> = open.iter().cloned().collect();
        while let Some(account) = queue.pop() {
            for signature in self.signatures(&account).await? {
                if skip.contains(signature.as_str()) {
                    continue;
                }
                let effect = match read.get(&signature) {
                    Some(effect) => effect.clone(),
                    None => {
                        let effect = self.effect(&signature, &token_accounts).await?;
                        read.insert(signature, effect.clone());
                        effect
                    }
                };
                for named in effect.token_accounts {
                    if token_accounts.insert(named.clone()) {
                        queue.push(named);
                    }
                }
            }
        }
        Ok(())
    }

    /// The wallet's movements. Stored transactions are not read again as long as their rows,
    /// with the new ones, still add up to the balances.
    async fn movements(&self, rows: &[Transaction]) -> Result<Vec<Movement>, String> {
        let (balances, open) = self.balances().await?;
        let mut stored = Vec::new();
        let mut skip: HashSet<&str> = HashSet::new();
        for row in rows {
            let Some(external_id) = row.external_id.as_deref() else {
                continue;
            };
            let Some((signature, _)) = external_id
                .strip_prefix("sol_")
                .and_then(|rest| rest.split_once('_'))
            else {
                continue;
            };
            let ticker = ["SOL", "USDC", "USDT", "EURC"]
                .into_iter()
                .find(|t| row.ticker.as_deref() == Some(*t));
            if let (Some(ticker), Some(quantity)) = (ticker, history::stored_quantity(row)) {
                skip.insert(signature);
                stored.push(Movement {
                    external_id: external_id.to_owned(),
                    date: row.date,
                    ticker,
                    quantity,
                    fee: None,
                    network: "Solana",
                    fee_only: false,
                    kind: history::kind_of(quantity),
                });
            }
        }

        let mut read = HashMap::new();
        self.effects(&open, &skip, &mut read).await?;
        let found = movements_of(&read);
        if adds_up(&balances, &stored, &found) {
            return Ok(stored.into_iter().chain(found).collect());
        }
        if !stored.is_empty() {
            // A row is missing or was altered: read the whole past again.
            self.effects(&open, &HashSet::new(), &mut read).await?;
            let found = movements_of(&read);
            if adds_up(&balances, &[], &found) {
                return Ok(found);
            }
        }
        Err("the transactions do not add up to the current balances".into())
    }
}

fn movements_of(read: &HashMap<String, Effect>) -> Vec<Movement> {
    let mut effects: Vec<&Effect> = read.values().collect();
    effects.sort_by(|a, b| {
        a.slot
            .cmp(&b.slot)
            .then_with(|| a.signature.cmp(&b.signature))
    });
    // Block times can step back: a spend is never dated before the coins it spends.
    let mut latest = NaiveDate::MIN;
    let mut movements = Vec::new();
    for effect in effects {
        latest = latest.max(effect.date);
        for (&ticker, &quantity) in &effect.nets {
            if quantity.is_zero() {
                continue;
            }
            let fee = effect.fee.filter(|_| ticker == "SOL");
            movements.push(Movement {
                external_id: format!("sol_{}_{ticker}", effect.signature),
                date: latest,
                ticker,
                quantity,
                fee,
                network: "Solana",
                fee_only: fee.is_some_and(|fee| quantity == -fee),
                kind: history::kind_of(quantity),
            });
        }
    }
    movements
}

/// Whether each asset's movements sum to its balance. Stored quantities are rounded to their
/// column, so each is allowed to be off by its last digit.
fn adds_up(
    balances: &BTreeMap<&'static str, Decimal>,
    stored: &[Movement],
    found: &[Movement],
) -> bool {
    let mut left: BTreeMap<&str, (Decimal, i64)> = balances
        .iter()
        .map(|(ticker, balance)| (*ticker, (*balance, 0)))
        .collect();
    for movement in found {
        left.entry(movement.ticker).or_default().0 -= movement.quantity;
    }
    for movement in stored {
        let asset = left.entry(movement.ticker).or_default();
        asset.0 -= movement.quantity;
        asset.1 += 1;
    }
    left.values()
        .all(|(rest, rounded)| rest.abs() <= Decimal::new(*rounded, history::QUANTITY_SCALE))
}
