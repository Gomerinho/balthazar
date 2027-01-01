//! A Solana wallet's past: every finalized transaction of the address and of its token accounts
//! (closed ones are found in the token balances of the wallet's own transactions) and of its stake
//! accounts (closed ones are found in the stake instructions the wallet signed), netted per asset.
//! What each epoch paid a stake account is in no transaction, and is asked for apart. The movements
//! must add up to the current balances, or nothing is written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::history::{self, Movement};
use super::rpc::{self, ErrorKind, WalletError};
use super::solana::{self, AtSlot, StakeAccount, TokenAccount, TokenAmount};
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
/// Highest Solana transaction version `effect` knows how to read; sent as a JSON integer.
const MAX_TRANSACTION_VERSION: u8 = 1;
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

pub async fn import(app: &AppState, wallet_id: i64, member_id: i64) -> Result<(), WalletError> {
    let Some((address, rows)) = history::stored(app, wallet_id, member_id).await? else {
        return Ok(());
    };
    let wallet = Wallet {
        state: app,
        address,
    };
    let movements = wallet.movements(&rows).await?;
    history::write(app, wallet_id, member_id, movements, true).await
}

/// One entry of `getSignaturesForAddress`.
#[derive(Deserialize)]
struct SignatureAnswer {
    signature: String,
    slot: u64,
}

/// What `getTransaction` answers, in `jsonParsed`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TransactionAnswer {
    slot: u64,
    /// Null when the node does not know it.
    block_time: Option<i64>,
    /// Null when the node did not keep it.
    meta: Option<Meta>,
    transaction: SignedMessage,
}

#[derive(Deserialize)]
struct SignedMessage {
    message: Message,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    account_keys: Vec<AccountKey>,
    instructions: Vec<Instruction>,
}

#[derive(Deserialize)]
struct AccountKey {
    pubkey: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    err: Option<Value>,
    fee: u64,
    pre_balances: Vec<u64>,
    post_balances: Vec<u64>,
    /// The three lists are left out of the transactions made before nodes recorded them.
    pre_token_balances: Option<Vec<TokenBalance>>,
    post_token_balances: Option<Vec<TokenBalance>>,
    inner_instructions: Option<Vec<InnerInstructions>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenBalance {
    account_index: usize,
    mint: String,
    /// Left out of old transactions.
    owner: Option<String>,
    ui_token_amount: TokenAmount,
}

#[derive(Deserialize)]
struct InnerInstructions {
    instructions: Vec<Instruction>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Instruction {
    program_id: String,
    /// Each program has its own shape, and one the node cannot read has none.
    parsed: Option<Value>,
}

/// An instruction of the stake program, its `info` shaped by its `type`.
#[derive(Deserialize)]
struct StakeInstruction {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    info: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Split {
    stake_account: String,
    new_split_account: String,
}

/// `merge`, `moveStake` and `moveLamports`.
#[derive(Deserialize)]
struct Merge {
    source: String,
    destination: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Authorize {
    stake_account: String,
    authority_type: String,
    /// Neither is named by the instructions that use a seed.
    authority: Option<String>,
    new_authority: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Initialize {
    stake_account: String,
    authorized: Authorized,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeChecked {
    stake_account: String,
    withdrawer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Withdraw {
    stake_account: String,
    withdraw_authority: String,
}

#[derive(Deserialize)]
struct Authorized {
    withdrawer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpochInfo {
    epoch: u64,
    slots_in_epoch: u64,
}

/// One entry of `getInflationReward`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reward {
    amount: u64,
    effective_slot: u64,
}

impl Wallet<'_> {
    /// One paced call, retried with a growing wait; a missing result is a failure.
    async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, WalletError> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let url = self.state.config.sync_url("solana");
        let mut attempt = 0;
        loop {
            tokio::time::sleep(PACE).await;
            let sent = rpc::post_json(self.state, url, &request);
            let answer = rpc::send_capped(sent, MAX_BODY_BYTES).await;
            let failure = match answer.and_then(rpc::result_of) {
                Ok(result) => return rpc::decode(result, method),
                Err(e) => e,
            };
            if attempt >= MAX_RETRIES {
                return Err(failure.during(method));
            }
            let wait = if failure.kind == ErrorKind::RateLimit {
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
    async fn holdings(&self) -> Result<Holdings, WalletError> {
        let liquid: AtSlot<u64> = self.call("getBalance", json!([self.address])).await?;
        let stakes: Vec<StakeAccount> = self
            .call(
                "getProgramAccounts",
                solana::stake_accounts_of(&self.address),
            )
            .await?;
        let sol = i128::from(liquid.value) + solana::staked(&stakes);
        let mut balances = BTreeMap::from([("SOL", solana::sol(sol)?)]);
        let tokens: AtSlot<Vec<TokenAccount>> = self
            .call(
                "getTokenAccountsByOwner",
                solana::token_accounts_of(&self.address),
            )
            .await?;
        let mut token_accounts = Vec::new();
        for account in tokens.value {
            if let Some((symbol, amount)) = account.held()? {
                *balances.entry(symbol).or_default() += amount;
                token_accounts.push(account.pubkey);
            }
        }
        Ok(Holdings {
            balances,
            token_accounts,
            stake_accounts: stakes.into_iter().map(|s| s.pubkey).collect(),
        })
    }

    /// Newest first, each with its slot.
    async fn signatures(&self, account: &str) -> Result<Vec<(String, u64)>, WalletError> {
        let mut all: Vec<(String, u64)> = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut options = json!({"limit": PAGE});
            if let Some((last, _)) = all.last() {
                options["before"] = json!(last);
            }
            let page: Vec<SignatureAnswer> = self
                .call("getSignaturesForAddress", json!([account, options]))
                .await?;
            let last_page = page.len() < PAGE;
            for SignatureAnswer { signature, slot } in page {
                if signature.len() > 90 || !signature.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Err(WalletError::shape("unreadable signature"));
                }
                all.push((signature, slot));
            }
            if last_page {
                return Ok(all);
            }
        }
        Err(WalletError::incomplete("too many transactions"))
    }

    async fn effect(
        &self,
        signature: &str,
        token_accounts: &BTreeSet<String>,
    ) -> Result<Effect, WalletError> {
        let tx: Option<TransactionAnswer> = self
            .call(
                "getTransaction",
                json!([
                    signature,
                    {
                        "encoding": "jsonParsed",
                        "maxSupportedTransactionVersion": MAX_TRANSACTION_VERSION
                    }
                ]),
            )
            .await?;
        let incomplete = || WalletError::incomplete("a transaction is missing");
        let tx = tx.ok_or_else(incomplete)?;
        let meta = tx.meta.ok_or_else(incomplete)?;
        let time = tx.block_time.ok_or_else(incomplete)?;
        let time = DateTime::from_timestamp(time, 0).ok_or_else(incomplete)?;
        let message = tx.transaction.message;
        let keys: Vec<&str> = message
            .account_keys
            .iter()
            .map(|k| k.pubkey.as_str())
            .collect();
        if meta.pre_balances.len() != keys.len() || meta.post_balances.len() != keys.len() {
            return Err(WalletError::shape(
                "a transaction gives another number of balances than of accounts",
            ));
        }

        let mut moved = HashMap::new();
        let balances = meta.pre_balances.iter().zip(&meta.post_balances);
        for (key, (before, after)) in keys.iter().zip(balances) {
            let after = i128::from(*after);
            let net = after - i128::from(*before);
            moved.insert((*key).to_owned(), Moved { net, after });
        }
        let mut nets: BTreeMap<&'static str, Decimal> = BTreeMap::new();
        let mut named = Vec::new();
        for (entries, sign) in [
            (meta.pre_token_balances, -Decimal::ONE),
            (meta.post_token_balances, Decimal::ONE),
        ] {
            for entry in entries.into_iter().flatten() {
                let Some(symbol) = solana::known_mint(&entry.mint) else {
                    continue;
                };
                let key = *keys
                    .get(entry.account_index)
                    .ok_or_else(|| WalletError::shape("a token balance names no account"))?;
                let own = match entry.owner {
                    Some(owner) => owner == self.address,
                    None => token_accounts.contains(key),
                };
                if own {
                    named.push(key.to_owned());
                    *nets.entry(symbol).or_default() += sign * entry.ui_token_amount.exact()?;
                }
            }
        }
        let fee = if keys.first() == Some(&self.address.as_str()) {
            Some(solana::sol(meta.fee.into())?)
        } else {
            None
        };
        let inner = meta.inner_instructions.into_iter().flatten();
        let instructions = message
            .instructions
            .into_iter()
            .chain(inner.flat_map(|i| i.instructions));
        Ok(Effect {
            signature: signature.to_owned(),
            slot: tx.slot,
            date: self.local_date(time),
            reward: !moved.contains_key(&self.address)
                && keys.iter().any(|k| TIP_PROGRAMS.contains(k)),
            lamports: moved,
            tokens: nets,
            fee,
            token_accounts: named,
            // A transaction that failed only took its fee.
            stakes: if meta.err.is_none() {
                self.stake_accounts(instructions)?
            } else {
                StakeAccounts::default()
            },
        })
    }

    /// Reads the stake instructions of a transaction.
    fn stake_accounts(
        &self,
        instructions: impl Iterator<Item = Instruction>,
    ) -> Result<StakeAccounts, WalletError> {
        let mut found = StakeAccounts::default();
        for instruction in instructions.filter(|i| i.program_id == solana::STAKE_PROGRAM_ID) {
            let Some(parsed) = instruction.parsed else {
                continue;
            };
            let what = "stake instruction";
            let StakeInstruction { kind, info } = rpc::decode(parsed, what)?;
            let (account, withdrawer) = match kind.as_str() {
                // Both keep the owner of the account they start from. The other way round, a
                // staking pool that pays out in stake would pass for the wallet's.
                "split" => {
                    let split: Split = rpc::decode(info, what)?;
                    let pair = (split.stake_account, split.new_split_account);
                    found.follow.push(pair);
                    continue;
                }
                "merge" | "moveStake" | "moveLamports" => {
                    let merge: Merge = rpc::decode(info, what)?;
                    found.follow.push((merge.destination, merge.source));
                    continue;
                }
                kind if kind.starts_with("authorize") => {
                    let change: Authorize = rpc::decode(info, what)?;
                    if change.authority_type == "Withdrawer"
                        && change.new_authority.as_ref() == Some(&self.address)
                        && change.authority.as_ref() != Some(&self.address)
                    {
                        found.own.push(change.stake_account.clone());
                        found.handed_over.push(change.stake_account);
                    }
                    continue;
                }
                "initialize" => {
                    let new: Initialize = rpc::decode(info, what)?;
                    (new.stake_account, new.authorized.withdrawer)
                }
                "initializeChecked" => {
                    let new: InitializeChecked = rpc::decode(info, what)?;
                    (new.stake_account, new.withdrawer)
                }
                "withdraw" => {
                    let out: Withdraw = rpc::decode(info, what)?;
                    (out.stake_account, out.withdraw_authority)
                }
                _ => continue,
            };
            if withdrawer == self.address {
                found.own.push(account);
            }
        }
        Ok(found)
    }

    /// Reads every transaction not in `skip`, following the token and stake accounts they name.
    async fn effects(
        &self,
        holdings: &Holdings,
        skip: &HashSet<&str>,
        reading: &mut Reading,
    ) -> Result<(), WalletError> {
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
    ) -> Result<(), WalletError> {
        if reading.stakes.is_empty() {
            return Ok(());
        }
        let EpochInfo {
            epoch: current,
            slots_in_epoch: length,
        } = self.call("getEpochInfo", json!([])).await?;
        if length == 0 {
            return Err(WalletError::shape("an epoch without slots"));
        }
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
                let paid: Vec<Option<Reward>> = self
                    .call("getInflationReward", json!([accounts, {"epoch": epoch}]))
                    .await?;
                if paid.len() != accounts.len() {
                    return Err(WalletError::shape("another number of rewards than asked"));
                }
                for (account, paid) in accounts.iter().zip(paid) {
                    let id = format!("{epoch}-{account}");
                    if let Some(paid) = paid.filter(|_| !skip.contains(id.as_str())) {
                        let amount = i128::from(paid.amount);
                        found.push((id, (*account).clone(), amount, paid.effective_slot));
                    }
                }
            }
        }
        let mut dates: HashMap<u64, NaiveDate> = HashMap::new();
        for (id, account, amount, slot) in found {
            let date = if let Some(date) = dates.get(&slot) {
                *date
            } else {
                let time: Option<i64> = self.call("getBlockTime", json!([slot])).await?;
                let time = time
                    .and_then(|t| DateTime::from_timestamp(t, 0))
                    .ok_or_else(|| WalletError::incomplete("the time of a reward is missing"))?;
                let date = self.local_date(time);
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
    async fn movements(&self, rows: &[Transaction]) -> Result<Vec<Movement>, WalletError> {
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
        Err(WalletError::incomplete(
            "the transactions do not add up to the current balances",
        ))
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
    ) -> Result<Vec<Movement>, WalletError> {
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
            let sol = solana::sol(sol.sum())?;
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
