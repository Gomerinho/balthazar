//! EvmWalletAdapter: one 0x address across every enabled EVM network, queried concurrently.
//!
//! A native-balance failure on any network fails the whole sync (dropping a chain would
//! understate net worth while marking the wallet synced); a token failure skips that token only.

use std::time::Duration;

use futures::future::{join_all, try_join_all};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};

use super::rpc::{self, ErrorKind, WalletBalance, WalletError};
use crate::AppState;

const BALANCE_OF_SELECTOR: &str = "0x70a08231";
/// Frankencoin's savings module: `savings(address)`, whose first word is the amount saved, and
/// `accruedInterest(address)`.
const SAVINGS_SELECTOR: &str = "0x1f7cdd5f";
const ACCRUED_INTEREST_SELECTOR: &str = "0x77267ec3";
const MESSAGE_ADDRESS_LIMIT: usize = 64;
const MAX_RETRIES: u32 = 2;
const RETRY_BACKOFF: Duration = Duration::from_millis(200);
/// Every enabled network's native coin has 18 decimals (ETH, BNB, POL, AVAX).
const NATIVE_DECIMALS: u32 = 18;

pub(super) struct Erc20Token {
    pub contract: &'static str,
    pub symbol: &'static str,
    pub decimals: u32,
    /// The Frankencoin savings module holding deposits of the token. A deposit leaves the wallet's
    /// `balanceOf` and mints no receipt token.
    savings: Option<&'static str>,
}

impl Erc20Token {
    /// The (contract, selector) reads that add up to what the member owns, interest not yet
    /// credited apart: that one grows at every block.
    pub fn reads(&self) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
        std::iter::once((self.contract, BALANCE_OF_SELECTOR))
            .chain(self.savings.map(|module| (module, SAVINGS_SELECTOR)))
    }
}

pub(super) struct EvmNetwork {
    pub display_name: &'static str,
    native_symbol: &'static str,
    /// The config.sync_url name of its RPC endpoint.
    url_key: &'static str,
    pub tokens: &'static [Erc20Token],
}

const fn token(contract: &'static str, symbol: &'static str, decimals: u32) -> Erc20Token {
    Erc20Token {
        contract,
        symbol,
        decimals,
        savings: None,
    }
}

const fn zchf(contract: &'static str, savings: &'static str) -> Erc20Token {
    Erc20Token {
        savings: Some(savings),
        ..token(contract, "ZCHF", 18)
    }
}

/// The call data of a read taking the address alone.
pub(super) fn call_data(selector: &str, address: &str) -> String {
    format!(
        "{selector}{:0>64}",
        address
            .strip_prefix("0x")
            .unwrap_or(address)
            .to_ascii_lowercase()
    )
}

/// A quantity as nodes write it: 0x, then hexadecimal digits. Never negative.
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct Quantity(pub i128);

impl TryFrom<String> for Quantity {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        parse_hex(&text).map(Self)
    }
}

/// The amount a token read answers: the first 32-byte word, as a struct getter returns several.
/// Without a contract at the address it answers "0x": nothing held.
#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct Held(pub i128);

impl TryFrom<String> for Held {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text == "0x" {
            return Ok(Self(0));
        }
        parse_hex(text.get(..66).ok_or("shorter than a word")?).map(Self)
    }
}

fn parse_hex(text: &str) -> Result<i128, &'static str> {
    let digits = text.strip_prefix("0x").ok_or("malformed hex")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("malformed hex");
    }
    match digits.trim_start_matches('0') {
        "" => Ok(0),
        significant => i128::from_str_radix(significant, 16).map_err(|_| "out of range"),
    }
}

/// Curated tokens only: ones the price service can price, at contracts verified by hand. BSC
/// stablecoins use 18 decimals, unlike the 6-decimal versions elsewhere.
pub(super) const NETWORKS: &[EvmNetwork] = &[
    EvmNetwork {
        display_name: "Ethereum",
        native_symbol: "ETH",
        url_key: "evm-ethereum",
        tokens: &[
            token("0xdAC17F958D2ee523a2206206994597C13D831ec7", "USDT", 6),
            token("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48", "USDC", 6),
            token("0x6B175474E89094C44Da98b954EedeAC495271d0F", "DAI", 18),
            zchf(
                "0xB58E61C3098d85632Df34EecfB899A1Ed80921cB",
                "0x27d9AD987BdE08a0d083ef7e0e4043C857A17B38",
            ),
            token("0x96c645D3D3706f793Ef52C19bBACe441900eD47D", "MPS", 0),
        ],
    },
    EvmNetwork {
        display_name: "BNB Chain",
        native_symbol: "BNB",
        url_key: "evm-bnb",
        tokens: &[
            token("0x55d398326f99059fF775485246999027B3197955", "USDT", 18),
            token("0x8AC76a51cc950d9822D68b83fE1Ad97B32Cd580d", "USDC", 18),
        ],
    },
    EvmNetwork {
        display_name: "Polygon",
        native_symbol: "POL",
        url_key: "evm-polygon",
        tokens: &[
            token("0xc2132D05D31c914a87C6611C10748AEb04B58e8F", "USDT", 6),
            token("0x3c499c542cEF5E3811e1192ce70d8cC03d5c3359", "USDC", 6),
        ],
    },
    EvmNetwork {
        display_name: "Arbitrum",
        native_symbol: "ETH",
        url_key: "evm-arbitrum",
        tokens: &[
            token("0xFd086bC7CD5C481DCC9C85ebE478A1C0b69FCbb9", "USDT", 6),
            token("0xaf88d065e77c8cC2239327C5EDb3A432268e5831", "USDC", 6),
        ],
    },
    EvmNetwork {
        display_name: "Optimism",
        native_symbol: "ETH",
        url_key: "evm-optimism",
        tokens: &[
            token("0x94b008aA00579c1307B0EF2c499aD98a8ce58e58", "USDT", 6),
            token("0x0b2C639c533813f4Aa9D7837CAf62653d097Ff85", "USDC", 6),
        ],
    },
    EvmNetwork {
        display_name: "Base",
        native_symbol: "ETH",
        url_key: "evm-base",
        tokens: &[
            token("0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913", "USDC", 6),
            zchf(
                "0xD4dD9e2F021BB459D5A5f6c24C12fE09c5D45553",
                "0x6426324Af1b14Df3cd03b2d500529083c5ea61BC",
            ),
        ],
    },
    EvmNetwork {
        display_name: "Avalanche C-Chain",
        native_symbol: "AVAX",
        url_key: "evm-avalanche",
        tokens: &[
            token("0x9702230A8Ea53601f5cD2dc00fDBc13d4dF4A8c7", "USDT", 6),
            token("0xB97EF9Ef8734C71904D8002F8b6Bc66Dd9c48a6E", "USDC", 6),
        ],
    },
];

pub(super) fn is_evm_address(address: &str) -> bool {
    address
        .strip_prefix("0x")
        .is_some_and(|hex| hex.len() == 40 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The add-wallet gate: a typo is a 400 naming the expected format.
pub fn validate_address(address: &str) -> Result<(), WalletError> {
    if is_evm_address(address) {
        return Ok(());
    }
    Err(WalletError::address(format!(
        "Invalid EVM address '{}' (expected 0x followed by 40 hex characters)",
        for_message(address)
    )))
}

/// Bounds and flattens a rejected address before it is echoed: truncated first (to
/// 64 UTF-16 units, as Java's substring), then every \s becomes a space.
fn for_message(address: &str) -> String {
    let mut bounded = String::new();
    let mut units = 0;
    let mut truncated = false;
    for c in address.chars() {
        units += c.len_utf16();
        if units > MESSAGE_ADDRESS_LIMIT {
            truncated = true;
            break;
        }
        bounded.push(c);
    }
    if truncated {
        bounded.push_str("...");
    }
    bounded
        .chars()
        .map(|c| {
            if matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// The networks whose past the history import reads.
pub(super) const HISTORY_NETWORKS: [&str; 2] = ["Ethereum", "Base"];

/// The balances, and whether the history networks explain all of them: every token was read and
/// no other network holds anything.
pub async fn fetch_balances(
    state: &AppState,
    address: &str,
) -> Result<(Vec<WalletBalance>, bool), WalletError> {
    // A stored address is re-checked: one written before the add-time gate is a sync failure.
    if !is_evm_address(address) {
        return Err(WalletError::address(
            "Malformed EVM address (expected 0x + 40 hex characters)",
        ));
    }
    let per_network = try_join_all(
        NETWORKS
            .iter()
            .map(|net| fetch_network(state, net, address)),
    )
    .await?;

    // The primary native leads whatever the completion order: the caller reads the first entry
    // as the account's display ticker. Its zero seed never becomes a holding.
    let mut by_symbol: Vec<(String, Decimal)> =
        vec![(NETWORKS[0].native_symbol.to_owned(), Decimal::ZERO)];
    let mut covered = true;
    for (net, (balances, failures)) in NETWORKS.iter().zip(&per_network) {
        let elsewhere = !HISTORY_NETWORKS.contains(&net.display_name)
            && balances.iter().any(|b| b.amount > Decimal::ZERO);
        covered &= *failures == 0 && !elsewhere;
    }
    for balance in per_network.into_iter().flat_map(|(balances, _)| balances) {
        if balance.amount <= Decimal::ZERO {
            continue;
        }
        match by_symbol.iter_mut().find(|(s, _)| *s == balance.symbol) {
            Some((_, amount)) => *amount += balance.amount,
            None => by_symbol.push((balance.symbol, balance.amount)),
        }
    }
    let balances = by_symbol
        .into_iter()
        .map(|(symbol, amount)| WalletBalance { symbol, amount })
        .collect();
    Ok((balances, covered))
}

async fn fetch_network(
    state: &AppState,
    net: &EvmNetwork,
    address: &str,
) -> Result<(Vec<WalletBalance>, usize), WalletError> {
    let url = state.config.sync_url(net.url_key);
    let native = fetch_native(state, url, net, address).await?;
    let tokens = join_all(
        net.tokens
            .iter()
            .map(|t| fetch_token(state, url, net, t, address)),
    )
    .await;
    let mut balances = vec![native];
    let mut failures = 0;
    for (token, outcome) in net.tokens.iter().zip(tokens) {
        match outcome {
            Ok(balance) => balances.push(balance),
            // The node no longer answers what this code reads: leaving the token out would show a
            // smaller wallet at every sync.
            Err(e) if e.kind == ErrorKind::Shape => return Err(e),
            Err(e) => {
                failures += 1;
                tracing::warn!(
                    "EVM token {} on {} failed: {} -- skipping token",
                    token.symbol,
                    net.display_name,
                    e.message
                );
            }
        }
    }
    if failures > 0 {
        tracing::warn!(
            "EVM {}: {failures} of {} tokens failed -- balance reported without them",
            net.display_name,
            net.tokens.len()
        );
    }
    Ok((balances, failures))
}

async fn fetch_native(
    state: &AppState,
    url: &str,
    net: &EvmNetwork,
    address: &str,
) -> Result<WalletBalance, WalletError> {
    let context = format!("{} eth_getBalance", net.display_name);
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "eth_getBalance",
        "params": [address, "latest"],
    });
    let Quantity(wei) = rpc::decode(call(state, url, &request, &context).await?, &context)?;
    Ok(WalletBalance::new(
        net.native_symbol,
        scaled(wei, NATIVE_DECIMALS, &context)?,
    ))
}

async fn fetch_token(
    state: &AppState,
    url: &str,
    net: &EvmNetwork,
    token: &Erc20Token,
    address: &str,
) -> Result<WalletBalance, WalletError> {
    let context = format!("{} balanceOf {}", net.display_name, token.symbol);
    let interest = token
        .savings
        .map(|module| (module, ACCRUED_INTEREST_SELECTOR));
    let mut raw = 0i128;
    for (contract, selector) in token.reads().chain(interest) {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "eth_call",
            "params": [{"to": contract, "data": call_data(selector, address)}, "latest"],
        });
        let answer = call(state, url, &request, &context).await?;
        let Held(held) = rpc::decode(answer, &context)?;
        raw = raw
            .checked_add(held)
            .ok_or_else(|| out_of_range(&context))?;
    }
    Ok(WalletBalance::new(
        token.symbol,
        scaled(raw, token.decimals, &context)?,
    ))
}

/// One RPC call with a per-attempt timeout and two retries on transport failures; a JSON-RPC
/// error payload is an answer, never retried, and an empty body is a failure.
async fn call(
    state: &AppState,
    url: &str,
    request: &Value,
    context: &str,
) -> Result<Value, WalletError> {
    let mut attempt = 0;
    loop {
        match rpc::send(rpc::post_json(state, url, request)).await {
            Ok(body) => return rpc::result_of(body).map_err(|e| e.during(context)),
            Err(e) if attempt >= MAX_RETRIES => {
                return Err(e.during("RPC failed").during(context));
            }
            Err(_) => {
                tokio::time::sleep(RETRY_BACKOFF * 2u32.pow(attempt)).await;
                attempt += 1;
            }
        }
    }
}

fn out_of_range(context: &str) -> WalletError {
    WalletError::shape(format!("{context}: balance out of range"))
}

/// raw / 10^decimals at that scale, exact.
fn scaled(raw: i128, decimals: u32, context: &str) -> Result<Decimal, WalletError> {
    Decimal::try_from_i128_with_scale(raw, decimals).map_err(|_| out_of_range(context))
}
