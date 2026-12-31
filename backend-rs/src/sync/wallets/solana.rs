//! SolanaWalletAdapter: SOL from getBalance and the wallet's stake accounts, plus the known SPL
//! tokens.

use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::rpc::{self, WalletBalance, WalletError};
use crate::AppState;

const SPL_TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub(super) const STAKE_PROGRAM_ID: &str = "Stake11111111111111111111111111111111111111";
/// Where a stake account stores its withdrawer, the one who owns the funds.
const WITHDRAWER_OFFSET: u32 = 44;
const LAMPORTS_SCALE: u32 = 9;

/// Mints we can price; an unknown mint has no EUR value and is skipped.
const KNOWN_MINTS: [(&str, &str); 4] = [
    ("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", "USDC"),
    ("HzwqbKZw8HxMN6bF2yFZNrht3c2iXXzpKcFu7uBEDKtr", "EURC"),
    ("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", "USDT"),
    ("pSo1f9nQXWgXibFtKf7NWYxb5enAM4qfP6UJSiXRQfL", "PSOL"),
];

pub(super) fn known_mint(mint: &str) -> Option<&'static str> {
    KNOWN_MINTS
        .iter()
        .find(|(known, _)| *known == mint)
        .map(|(_, ticker)| *ticker)
}

/// Every ticker a Solana wallet can hold.
pub(super) fn tickers() -> impl Iterator<Item = &'static str> {
    std::iter::once("SOL").chain(KNOWN_MINTS.iter().map(|(_, ticker)| *ticker))
}

pub async fn fetch_balances(
    state: &AppState,
    address: &str,
) -> Result<Vec<WalletBalance>, WalletError> {
    let mut sol = fetch_sol(state, address).await?;
    sol.amount += fetch_staked(state, address).await?;
    let mut balances = vec![sol];
    balances.extend(fetch_spl_tokens(state, address).await?);
    Ok(balances)
}

/// An answer wrapped with the slot it was read at.
#[derive(Deserialize)]
pub(super) struct AtSlot<T> {
    pub value: T,
}

/// One stake account of `getProgramAccounts`.
#[derive(Deserialize)]
pub(super) struct StakeAccount {
    pub pubkey: String,
    account: StakeLamports,
}

#[derive(Deserialize)]
struct StakeLamports {
    lamports: u64,
}

/// What the wallet's stake accounts hold together, in lamports.
pub(super) fn staked(accounts: &[StakeAccount]) -> i128 {
    accounts
        .iter()
        .map(|a| i128::from(a.account.lamports))
        .sum()
}

/// One account of `getTokenAccountsByOwner`, in `jsonParsed`.
#[derive(Deserialize)]
pub(super) struct TokenAccount {
    pub pubkey: String,
    account: TokenAccountBody,
}

#[derive(Deserialize)]
struct TokenAccountBody {
    data: TokenAccountData,
}

#[derive(Deserialize)]
struct TokenAccountData {
    parsed: ParsedTokenAccount,
}

#[derive(Deserialize)]
struct ParsedTokenAccount {
    info: TokenAccountInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenAccountInfo {
    mint: String,
    token_amount: TokenAmount,
}

impl TokenAccount {
    /// The ticker and amount it holds; None for a mint we do not follow.
    pub fn held(&self) -> Result<Option<(&'static str, Decimal)>, WalletError> {
        let info = &self.account.data.parsed.info;
        known_mint(&info.mint)
            .map(|symbol| Ok((symbol, info.token_amount.exact()?)))
            .transpose()
    }
}

#[derive(Deserialize)]
pub(super) struct TokenAmount {
    /// The whole number of the token's smallest unit, as text.
    amount: String,
    decimals: u32,
}

impl TokenAmount {
    pub fn exact(&self) -> Result<Decimal, WalletError> {
        let raw = self.amount.parse::<u64>().ok();
        raw.and_then(|raw| Decimal::try_from_i128_with_scale(raw.into(), self.decimals).ok())
            .ok_or_else(|| WalletError::shape("unreadable token amount"))
    }
}

pub(super) fn sol(lamports: i128) -> Result<Decimal, WalletError> {
    Decimal::try_from_i128_with_scale(lamports, LAMPORTS_SCALE)
        .map_err(|_| WalletError::shape("SOL amount out of range"))
}

async fn call<T: DeserializeOwned>(
    state: &AppState,
    method: &str,
    params: Value,
) -> Result<T, WalletError> {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let url = state.config.sync_url("solana");
    let what = format!("Solana {method}");
    let result = rpc::send(rpc::post_json(state, url, &request))
        .await
        .and_then(rpc::result_of)
        .map_err(|e| e.during(&what))?;
    rpc::decode(result, &what)
}

async fn fetch_sol(state: &AppState, address: &str) -> Result<WalletBalance, WalletError> {
    let liquid: AtSlot<u64> = call(state, "getBalance", json!([address])).await?;
    Ok(WalletBalance::new("SOL", sol(liquid.value.into())?))
}

/// The `getProgramAccounts` parameters for every stake account the wallet can withdraw from,
/// whatever its delegation state.
pub(super) fn stake_accounts_of(address: &str) -> Value {
    json!([STAKE_PROGRAM_ID, {
        "encoding": "base64",
        "dataSlice": {"offset": 0, "length": 0},
        "filters": [{"memcmp": {"offset": WITHDRAWER_OFFSET, "bytes": address}}],
    }])
}

/// The `getTokenAccountsByOwner` parameters for every token account of the wallet.
pub(super) fn token_accounts_of(address: &str) -> Value {
    json!([address, {"programId": SPL_TOKEN_PROGRAM_ID}, {"encoding": "jsonParsed"}])
}

async fn fetch_staked(state: &AppState, address: &str) -> Result<Decimal, WalletError> {
    let params = stake_accounts_of(address);
    let accounts: Vec<StakeAccount> = call(state, "getProgramAccounts", params).await?;
    sol(staked(&accounts))
}

/// One balance per non-zero, recognised SPL token symbol (multiple token accounts of the same
/// mint are summed).
async fn fetch_spl_tokens(
    state: &AppState,
    address: &str,
) -> Result<Vec<WalletBalance>, WalletError> {
    let params = token_accounts_of(address);
    let accounts: AtSlot<Vec<TokenAccount>> =
        call(state, "getTokenAccountsByOwner", params).await?;
    let mut tokens: Vec<WalletBalance> = Vec::new();
    for account in &accounts.value {
        let Some((symbol, amount)) = account.held()?.filter(|(_, amount)| !amount.is_zero()) else {
            continue;
        };
        match tokens.iter_mut().find(|t| t.symbol == symbol) {
            Some(existing) => existing.amount += amount,
            None => tokens.push(WalletBalance::new(symbol, amount)),
        }
    }
    Ok(tokens)
}
