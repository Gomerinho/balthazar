//! A Solana wallet's past: every finalized transaction of the address and of its token accounts
//! (closed ones are found in the token balances of the wallet's own transactions) and of its stake
//! accounts (closed ones are found in the stake instructions the wallet signed), netted per asset.
//! What each epoch paid a stake account is in no transaction, and is asked for apart. The movements
//! must add up to the current balances, or nothing is written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::history::{self, Movement};
use super::rpc;
use super::solana::{self, SPL_TOKEN_PROGRAM_ID};
use crate::AppState;
use crate::ledger::model::{KIND_REWARD, Transaction};

const PAGE: usize = 1_000;
const MAX_PAGES: usize = 20;
/// The public node counts the requests of a method over this long, and refuses those past its limit.
const LIMIT_WINDOW: Duration = Duration::from_secs(10);
const PACE: Duration = Duration::from_millis(260);
const MAX_RETRIES: u32 = 5;
const RETRY_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// How many addresses the public node takes in one `getInflationReward`.
const REWARD_ADDRESSES: usize = 30;
/// It answers five of these calls per window.
const REWARD_BURST: usize = 4;
/// Jito's programs that hand stakers their share of the validator's tips and priority fees.
const TIP_PROGRAMS: [&str; 2] = [
    "4R3gSG8BpU4t19KYj8CfnbtRpnT8gtk4dvTHxVRwc2r7",
    "Priority6weCZ5HwDn29NxLFpb7TDp2iLZ6XKc5e8d3",
];

/// What one transaction, or the reward of one epoch, did to the wallet.
#[derive(Clone)]
struct Effect {
    signature: String,
    slot: u64,
    date: NaiveDate,
    /// By account: those of the wallet are only known once everything is read.
    lamports: HashMap<String, Moved>,
    tokens: BTreeMap<&'static str, Decimal>,
    /// Paid by the network for staking.
    reward: bool,
    /// In SOL, when the wallet paid it.
    fee: Option<Decimal>,
    /// The wallet's token accounts the transaction names.
    token_accounts: Vec<String>,
    stakes: StakeAccounts,
}

/// What an account held once the transaction was done, and how much of it the transaction moved.
#[derive(Clone, Copy)]
struct Moved {
    net: i128,
    after: i128,
}

/// What the stake instructions of one transaction say of who owns which account.
#[derive(Clone, Default)]
struct StakeAccounts {
    /// Those the wallet can withdraw from.
    own: Vec<String>,
    /// Among them, those another owner hands over.
    handed_over: Vec<String>,
    /// Pairs where the second is the wallet's when the first is.
    follow: Vec<(String, String)>,
}

/// The life of a stake account in the wallet, by slot.
#[derive(Clone)]
struct Span {
    first: u64,
    last: u64,
    /// The transaction that gave it to the wallet, when somebody else owned it before.
    handed_over: Option<String>,
}

/// What the wallet holds now.
struct Holdings {
    balances: BTreeMap<&'static str, Decimal>,
    token_accounts: Vec<String>,
    stake_accounts: Vec<String>,
}

/// Everything read so far.
#[derive(Default)]
struct Reading {
    effects: HashMap<String, Effect>,
    stakes: BTreeMap<String, Span>,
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
            let wait = if failure.contains("429") {
                LIMIT_WINDOW
            } else {
                RETRY_BACKOFF * 2u32.pow(attempt)
            };
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    /// The current balances by asset, with the open token accounts of the known mints and the
    /// stake accounts.
    async fn holdings(&self) -> Result<Holdings, String> {
        let sol = self.call("getBalance", json!([self.address])).await?;
        let mut sol = integer(sol.get("value"))?;
        let stakes = self
            .call(
                "getProgramAccounts",
                solana::stake_accounts_of(&self.address),
            )
            .await?;
        let mut stake_accounts = Vec::new();
        for stake in stakes.as_array().ok_or("unreadable stake accounts")? {
            sol += integer(stake.pointer("/account/lamports"))?;
            let pubkey = stake.get("pubkey").and_then(Value::as_str);
            stake_accounts.push(pubkey.ok_or("unreadable stake accounts")?.to_owned());
        }
        let mut balances = BTreeMap::from([("SOL", lamports(sol)?)]);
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
        Ok(Holdings {
            balances,
            token_accounts: accounts,
            stake_accounts,
        })
    }

    /// Newest first, each with its slot.
    async fn signatures(&self, account: &str) -> Result<Vec<(String, u64)>, String> {
        let mut all: Vec<(String, u64)> = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut options = json!({"limit": PAGE});
            if let Some((last, _)) = all.last() {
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
                let slot = entry.get("slot").and_then(Value::as_u64);
                all.push((signature.to_owned(), slot.ok_or("unreadable signatures")?));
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

        let mut moved = HashMap::new();
        for (index, key) in keys.iter().enumerate() {
            let at = |name: &str| integer(meta.get(name).and_then(|b| b.get(index)));
            let after = at("postBalances")?;
            let net = after - at("preBalances")?;
            moved.insert((*key).to_owned(), Moved { net, after });
        }
        let mut nets: BTreeMap<&'static str, Decimal> = BTreeMap::new();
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
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| keys.get(i).copied());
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
            date: self.local_date(time),
            reward: !moved.contains_key(&self.address)
                && keys.iter().any(|k| TIP_PROGRAMS.contains(k)),
            lamports: moved,
            tokens: nets,
            fee,
            token_accounts: named,
            // A transaction that failed only took its fee.
            stakes: if meta.get("err").is_none_or(Value::is_null) {
                self.stake_accounts(&tx)
            } else {
                StakeAccounts::default()
            },
        })
    }

    /// Reads the stake instructions of a transaction, inner ones included.
    fn stake_accounts(&self, tx: &Value) -> StakeAccounts {
        let list = |v: Option<&Value>| v.and_then(Value::as_array).cloned().unwrap_or_default();
        let mut instructions = list(tx.pointer("/transaction/message/instructions"));
        for inner in list(tx.pointer("/meta/innerInstructions")) {
            instructions.extend(list(inner.get("instructions")));
        }
        let mut found = StakeAccounts::default();
        for instruction in &instructions {
            let text = |path: &str| instruction.pointer(path).and_then(Value::as_str);
            if text("/programId") != Some(solana::STAKE_PROGRAM_ID) {
                continue;
            }
            let info = |name: &str| text(&format!("/parsed/info/{name}")).map(str::to_owned);
            let mine = |name: &str| info(name).as_deref() == Some(&self.address);
            let account = info("stakeAccount");
            match text("/parsed/type") {
                // Both keep the owner of the account they start from. The other way round, a
                // staking pool that pays out in stake would pass for the wallet's.
                Some("split") => found.follow.extend(account.zip(info("newSplitAccount"))),
                Some("merge" | "moveStake" | "moveLamports") => {
                    found.follow.extend(info("destination").zip(info("source")));
                }
                Some(kind) if kind.starts_with("authorize") => {
                    if info("authorityType").as_deref() == Some("Withdrawer")
                        && mine("newAuthority")
                        && !mine("authority")
                    {
                        found.own.extend(account.clone());
                        found.handed_over.extend(account);
                    }
                }
                _ if mine("authorized/withdrawer")
                    || mine("withdrawer")
                    || mine("withdrawAuthority") =>
                {
                    found.own.extend(account);
                }
                _ => {}
            }
        }
        found
    }

    /// Reads every transaction not in `skip`, following the token and stake accounts they name.
    async fn effects(
        &self,
        holdings: &Holdings,
        skip: &HashSet<&str>,
        reading: &mut Reading,
    ) -> Result<(), String> {
        let mut queue = vec![self.address.clone()];
        queue.extend(holdings.token_accounts.iter().cloned());
        queue.extend(holdings.stake_accounts.iter().cloned());
        let mut token_accounts: BTreeSet<String> =
            holdings.token_accounts.iter().cloned().collect();
        let mut stake_accounts: BTreeSet<String> =
            holdings.stake_accounts.iter().cloned().collect();
        while let Some(account) = queue.pop() {
            let signatures = self.signatures(&account).await?;
            let staked = stake_accounts.contains(&account);
            // An account whose first transaction made no row may come from another owner: the
            // transaction that handed it over is looked for again.
            let whole = staked
                && signatures
                    .last()
                    .is_some_and(|(first, _)| !skip.contains(first.as_str()));
            let mut listed = Vec::new();
            for (signature, _) in &signatures {
                if skip.contains(signature.as_str()) && !whole {
                    continue;
                }
                let effect = if let Some(effect) = reading.effects.get(signature) {
                    effect.clone()
                } else {
                    let effect = self.effect(signature, &token_accounts).await?;
                    reading.effects.insert(signature.clone(), effect.clone());
                    effect
                };
                listed.push(effect);
            }
            let mut since = 0;
            if staked && let (Some(last), Some(first)) = (signatures.first(), signatures.last()) {
                let handover = listed
                    .iter()
                    .find(|e| e.stakes.handed_over.contains(&account));
                since = handover.map_or(first.1, |e| e.slot);
                let span = Span {
                    first: since,
                    last: last.1,
                    handed_over: handover.map(|e| e.signature.clone()),
                };
                reading.stakes.insert(account.clone(), span);
            }
            for effect in listed {
                for named in effect.token_accounts {
                    if token_accounts.insert(named.clone()) {
                        queue.push(named);
                    }
                }
                let followed = effect
                    .stakes
                    .follow
                    .into_iter()
                    .filter(|(known, _)| staked && *known == account && effect.slot >= since);
                let own = effect.stakes.own.into_iter();
                for named in own.chain(followed.map(|(_, named)| named)) {
                    if stake_accounts.insert(named.clone()) {
                        queue.push(named);
                    }
                }
            }
        }
        Ok(())
    }

    /// Reads what each finished epoch paid the stake accounts, from the last one in `skip` on.
    async fn rewards(
        &self,
        holdings: &Holdings,
        skip: &HashSet<&str>,
        reading: &mut Reading,
    ) -> Result<(), String> {
        if reading.stakes.is_empty() {
            return Ok(());
        }
        let info = self.call("getEpochInfo", json!([])).await?;
        let number = |name: &str| info.get(name).and_then(Value::as_u64);
        let (Some(current), Some(length @ 1..)) = (number("epoch"), number("slotsInEpoch")) else {
            return Err("unreadable epoch".into());
        };
        let mut known: HashMap<&str, u64> = HashMap::new();
        for id in skip {
            if let Some((epoch, account)) = id.split_once('-')
                && let Ok(epoch) = epoch.parse::<u64>()
            {
                let last = known.entry(account).or_default();
                *last = epoch.max(*last);
            }
        }
        // An epoch is paid at the start of the next one, so not to an account closed during it.
        let mut asked: BTreeMap<u64, Vec<&String>> = BTreeMap::new();
        for (account, span) in &reading.stakes {
            let first = span.first / length;
            let first = known
                .get(account.as_str())
                .map_or(first, |last| first.max(*last));
            let end = if holdings.stake_accounts.contains(account) {
                current
            } else {
                span.last / length
            };
            for epoch in first..end {
                asked.entry(epoch).or_default().push(account);
            }
        }
        let mut found = Vec::new();
        let mut calls = 0;
        for (epoch, accounts) in asked {
            for accounts in accounts.chunks(REWARD_ADDRESSES) {
                if calls > 0 && calls % REWARD_BURST == 0 {
                    tokio::time::sleep(LIMIT_WINDOW).await;
                }
                calls += 1;
                let paid = self
                    .call("getInflationReward", json!([accounts, {"epoch": epoch}]))
                    .await?;
                let paid = paid.as_array().filter(|p| p.len() == accounts.len());
                for (account, paid) in accounts.iter().zip(paid.ok_or("unreadable rewards")?) {
                    let id = format!("{epoch}-{account}");
                    if paid.is_null() || skip.contains(id.as_str()) {
                        continue;
                    }
                    let amount = integer(paid.get("amount"))?;
                    let slot = paid.get("effectiveSlot").and_then(Value::as_u64);
                    found.push((
                        id,
                        (*account).clone(),
                        amount,
                        slot.ok_or("unreadable rewards")?,
                    ));
                }
            }
        }
        let mut dates: HashMap<u64, NaiveDate> = HashMap::new();
        for (id, account, amount, slot) in found {
            let date = if let Some(date) = dates.get(&slot) {
                *date
            } else {
                let time = self.call("getBlockTime", json!([slot])).await?;
                let time = time.as_i64().and_then(|t| DateTime::from_timestamp(t, 0));
                let date = self.local_date(time.ok_or("unreadable rewards")?);
                dates.insert(slot, date);
                date
            };
            let effect = Effect {
                signature: id.clone(),
                slot,
                date,
                lamports: HashMap::from([(
                    account,
                    Moved {
                        net: amount,
                        after: amount,
                    },
                )]),
                tokens: BTreeMap::new(),
                reward: true,
                fee: None,
                token_accounts: Vec::new(),
                stakes: StakeAccounts::default(),
            };
            reading.effects.insert(id, effect);
        }
        Ok(())
    }

    fn local_date(&self, time: DateTime<Utc>) -> NaiveDate {
        time.with_timezone(&self.state.clock.zone()).date_naive()
    }

    /// The wallet's movements. Stored transactions are not read again as long as their rows,
    /// with the new ones, still add up to the balances.
    async fn movements(&self, rows: &[Transaction]) -> Result<Vec<Movement>, String> {
        let holdings = self.holdings().await?;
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
            let ticker = solana::tickers().find(|t| row.ticker.as_deref() == Some(*t));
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
                    kind: Some(history::kind_of(quantity)),
                });
            }
        }

        let mut reading = Reading::default();
        self.effects(&holdings, &skip, &mut reading).await?;
        self.rewards(&holdings, &skip, &mut reading).await?;
        let found = self.movements_of(&reading, &skip)?;
        if adds_up(&holdings.balances, &stored, &found) {
            return Ok(stored.into_iter().chain(found).collect());
        }
        if !stored.is_empty() {
            // A row is missing or was altered: read the whole past again.
            let all = HashSet::new();
            self.effects(&holdings, &all, &mut reading).await?;
            self.rewards(&holdings, &all, &mut reading).await?;
            let found = self.movements_of(&reading, &all)?;
            if adds_up(&holdings.balances, &[], &found) {
                return Ok(found);
            }
        }
        Err("the transactions do not add up to the current balances".into())
    }

    /// What `effect` moved on an account of the wallet, in lamports.
    fn moved(&self, reading: &Reading, effect: &Effect, account: &str, moved: Moved) -> i128 {
        if account == self.address {
            return moved.net;
        }
        match reading.stakes.get(account) {
            // An account handed over arrives with all it holds; what came before is not ours.
            Some(span) if span.handed_over.as_ref() == Some(&effect.signature) => moved.after,
            Some(span) if effect.slot >= span.first => moved.net,
            _ => 0,
        }
    }

    /// The movements of the effects not in `skip`.
    fn movements_of(
        &self,
        reading: &Reading,
        skip: &HashSet<&str>,
    ) -> Result<Vec<Movement>, String> {
        let effects = reading.effects.values();
        let mut effects: Vec<&Effect> = effects
            .filter(|e| !skip.contains(e.signature.as_str()))
            .collect();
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
            let own = effect.lamports.iter();
            let sol = own.map(|(account, moved)| self.moved(reading, effect, account, *moved));
            let sol = lamports(sol.sum())?;
            // A SOL movement of zero still takes back the row an earlier read stored for it.
            let tokens = effect.tokens.iter().filter(|(_, net)| !net.is_zero());
            for (ticker, quantity) in tokens.map(|(t, q)| (*t, *q)).chain([("SOL", sol)]) {
                let fee = effect.fee.filter(|_| ticker == "SOL");
                movements.push(Movement {
                    external_id: format!("sol_{}_{ticker}", effect.signature),
                    date: latest,
                    ticker,
                    quantity,
                    fee,
                    network: "Solana",
                    fee_only: fee.is_some_and(|fee| quantity == -fee),
                    kind: Some(
                        if effect.reward && ticker == "SOL" && quantity > Decimal::ZERO {
                            KIND_REWARD
                        } else {
                            history::kind_of(quantity)
                        },
                    ),
                });
            }
        }
        Ok(movements)
    }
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
