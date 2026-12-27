//! SolanaWalletAdapter: SOL from getBalance and the wallet's stake accounts, plus the known SPL
//! tokens.

use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::rpc::{self, WalletBalance, WalletError, as_long, parse_decimal, text_or};
use crate::AppState;

pub(super) const SPL_TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const STAKE_PROGRAM_ID: &str = "Stake11111111111111111111111111111111111111";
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

/// The balances, and whether the transaction history explains them all: it does not read stake
/// accounts.
pub async fn fetch_balances(
    state: &AppState,
    address: &str,
) -> Result<(Vec<WalletBalance>, bool), WalletError> {
    let mut sol = fetch_sol(state, address).await?;
    let staked = fetch_staked(state, address).await?;
    sol.amount += staked;
    let mut balances = vec![sol];
    balances.extend(fetch_spl_tokens(state, address).await?);
    Ok((balances, staked.is_zero()))
}

async fn call(state: &AppState, request: &Value) -> Result<Option<Value>, WalletError> {
    rpc::send(rpc::post_json(
        state,
        state.config.sync_url("solana"),
        request,
    ))
    .await
    .map_err(|e| WalletError::unexpected(format!("Solana RPC failed - {}", e.0)))
}

async fn fetch_sol(state: &AppState, address: &str) -> Result<WalletBalance, WalletError> {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "getBalance", "params": [address]});
    let response = call(state, &request).await?.unwrap_or(Value::Null);
    let context = "Solana getBalance";
    if response.is_null() {
        return Err(WalletError::rpc(format!(
            "{context}: RPC returned no response"
        )));
    }
    let result = rpc::require_result(&response, context)?;
    let lamports = as_long(result.get("value"));
    Ok(WalletBalance::new(
        "SOL",
        Decimal::from_i128_with_scale(i128::from(lamports), LAMPORTS_SCALE),
    ))
}

/// The SOL in every stake account the wallet can withdraw from, whatever its delegation state.
async fn fetch_staked(state: &AppState, address: &str) -> Result<Decimal, WalletError> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "getProgramAccounts",
        "params": [STAKE_PROGRAM_ID, {
            "encoding": "base64",
            "dataSlice": {"offset": 0, "length": 0},
            "filters": [{"memcmp": {"offset": WITHDRAWER_OFFSET, "bytes": address}}],
        }],
    });
    let response = call(state, &request).await?.unwrap_or(Value::Null);
    let context = "Solana getProgramAccounts";
    let unreadable = || WalletError::rpc(format!("{context}: unreadable stake accounts"));
    let accounts = rpc::require_result(&response, context)?
        .as_array()
        .ok_or_else(unreadable)?;
    let mut lamports: i128 = 0;
    for account in accounts {
        let held = account
            .pointer("/account/lamports")
            .and_then(Value::as_u64)
            .ok_or_else(unreadable)?;
        lamports += i128::from(held);
    }
    Decimal::try_from_i128_with_scale(lamports, LAMPORTS_SCALE).map_err(|_| unreadable())
}

/// One balance per non-zero, recognised SPL token symbol (multiple token accounts of the same
/// mint are summed). A corrupt amount skips that token account rather than hiding SOL and every
/// other token.
async fn fetch_spl_tokens(
    state: &AppState,
    address: &str,
) -> Result<Vec<WalletBalance>, WalletError> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "getTokenAccountsByOwner",
        "params": [address, {"programId": SPL_TOKEN_PROGRAM_ID}, {"encoding": "jsonParsed"}],
    });
    let response = call(state, &request).await?.unwrap_or(Value::Null);
    let context = "Solana getTokenAccountsByOwner";
    if response.is_null() {
        return Err(WalletError::rpc(format!(
            "{context}: RPC returned no response"
        )));
    }
    let Some(accounts) = rpc::require_result(&response, context)?
        .get("value")
        .and_then(Value::as_array)
    else {
        tracing::warn!("Solana getTokenAccountsByOwner returned a non-array 'value'");
        return Ok(Vec::new());
    };
    let mut tokens: Vec<WalletBalance> = Vec::new();
    for account in accounts {
        let info = account
            .get("account")
            .and_then(|a| a.get("data"))
            .and_then(|d| d.get("parsed"))
            .and_then(|p| p.get("info"));
        let mint = text_or(info.and_then(|i| i.get("mint")), "");
        let Some(symbol) = known_mint(&mint) else {
            continue;
        };
        let ui_amount = text_or(
            info.and_then(|i| i.get("tokenAmount"))
                .and_then(|t| t.get("uiAmountString")),
            "0",
        );
        let Some(amount) = parse_decimal(&ui_amount) else {
            tracing::error!("Failed to parse SPL token balance for mint {mint}: '{ui_amount}'");
            continue;
        };
        if amount <= Decimal::ZERO {
            continue;
        }
        match tokens.iter_mut().find(|t| t.symbol == symbol) {
            Some(existing) => existing.amount += amount,
            None => tokens.push(WalletBalance::new(symbol, amount)),
        }
    }
    Ok(tokens)
}
