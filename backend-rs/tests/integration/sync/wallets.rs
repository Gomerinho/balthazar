//! On-chain wallets: WalletController over HTTP, the chains stubbed with wiremock.

use crate::connectors::support::{assert_left_alone, keep_by_hand};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::NaiveDate;
use http::StatusCode;
use picsou::sync::wallets::{self, Chain, WalletPrices};
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::writer_free::{Slow, stays_writable_while};

const EVM_ADDRESS: &str = "0x52908400098527886E0F7030069857D2E4169EE7";
const SOL_ADDRESS: &str = "So1anaTestAddress1111111111111111111111111";
const USDC_ETH: &str = "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48";
const USDC_BASE: &str = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913";
const ZCHF_BASE: (&str, &str) = (
    "0xD4dD9e2F021BB459D5A5f6c24C12fE09c5D45553",
    "0x6426324Af1b14Df3cd03b2d500529083c5ea61BC",
);
const USDT_ETH: &str = "0xdAC17F958D2ee523a2206206994597C13D831ec7";
/// BIP84's published reference account and its first receive and change addresses.
const BIP84_ZPUB: &str = "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs";
const BIP84_RECEIVE_0: &str = "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu";
const BIP84_CHANGE_0: &str = "bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el";

const NETWORKS: [(&str, &str); 7] = [
    ("EVM_ETHEREUM_RPC_URL", "ethereum"),
    ("EVM_BNB_RPC_URL", "bnb"),
    ("EVM_POLYGON_RPC_URL", "polygon"),
    ("EVM_ARBITRUM_RPC_URL", "arbitrum"),
    ("EVM_OPTIMISM_RPC_URL", "optimism"),
    ("EVM_BASE_RPC_URL", "base"),
    ("EVM_AVALANCHE_RPC_URL", "avalanche"),
];

fn num(text: &str) -> Value {
    serde_json::from_str(text).expect("number literal")
}

fn d(value: &str) -> Decimal {
    value.parse().expect("decimal literal")
}

/// Live prices, and the daily closes by ticker.
struct FixedPrices(
    HashMap<String, Decimal>,
    HashMap<String, Vec<(NaiveDate, Decimal)>>,
);

#[async_trait]
impl WalletPrices for FixedPrices {
    async fn refresh_prices(
        &self,
        tickers: &BTreeSet<String>,
        _today: NaiveDate,
    ) -> HashMap<String, Decimal> {
        tickers
            .iter()
            .filter_map(|t| self.0.get(t).map(|p| (t.clone(), *p)))
            .collect()
    }

    async fn daily_history(
        &self,
        ticker: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Vec<(NaiveDate, Decimal)> {
        let within = |day: &NaiveDate| *day >= from && *day <= to;
        let closes = self.1.get(ticker).into_iter().flatten();
        closes.filter(|(day, _)| within(day)).copied().collect()
    }
}

struct Harness {
    app: TestApp,
    chain: MockServer,
    client: Client,
    member_id: i64,
}

impl Harness {
    async fn new() -> Self {
        Self::with_env(&[]).await
    }

    async fn with_env(env: &[(&str, String)]) -> Self {
        let chain = MockServer::start().await;
        let mut builder = TestApp::builder().with_admin();
        for (key, value) in env {
            builder = builder.env(key, value.clone());
        }
        let mut builder = builder
            .env("BITCOIN_API_URL", chain.uri())
            .env(
                "EVM_ETHEREUM_HISTORY_RPC_URL",
                format!("{}/history/ethereum", chain.uri()),
            )
            .env(
                "EVM_BASE_HISTORY_RPC_URL",
                format!("{}/history/base", chain.uri()),
            )
            .env("SOLANA_RPC_URL", format!("{}/solana", chain.uri()));
        for (key, name) in NETWORKS {
            builder = builder.env(key, format!("{}/evm/{name}", chain.uri()));
        }
        let app = builder.spawn().await;
        let (_, member_id) = app.create_member("alex", "password-1234").await;
        let client = app.login("alex", "password-1234").await;
        Self {
            app,
            chain,
            client,
            member_id,
        }
    }

    fn prices(&self, prices: &[(&str, &str)]) {
        self.prices_with_history(prices, &[]);
    }

    /// Live prices, and the BTC closes of the given days of January 2026.
    fn prices_with_history(&self, prices: &[(&str, &str)], closes: &[(u32, &str)]) {
        let closes = closes.iter().map(|(day, p)| (jan(*day), d(p))).collect();
        let closes = HashMap::from([("BTC".to_owned(), closes)]);
        let prices = prices
            .iter()
            .map(|(t, p)| ((*t).to_owned(), d(p)))
            .collect();
        self.app
            .state
            .sync
            .wallets
            .set_prices(Arc::new(FixedPrices(prices, closes)));
    }

    /// The same price for a ticker on every day of the list, live and past.
    fn steady_prices(&self, prices: &[(&str, &str, &[u32])]) {
        let live = prices.iter().map(|(t, p, _)| ((*t).to_owned(), d(p)));
        let closes = prices.iter().map(|(t, p, days)| {
            let days = days.iter().map(|day| (jan(*day), d(p))).collect();
            ((*t).to_owned(), days)
        });
        self.app
            .state
            .sync
            .wallets
            .set_prices(Arc::new(FixedPrices(live.collect(), closes.collect())));
    }

    async fn settle(&self) {
        self.app.state.sync.wallets.history_settled().await;
    }

    async fn add(
        &self,
        chain: &str,
        address: &str,
        label: Option<&str>,
    ) -> picsou::testing::Response {
        self.client
            .post("/api/crypto/wallet")
            .json(&json!({"chain": chain, "address": address, "label": label}))
            .send()
            .await
    }

    async fn wallets(&self) -> Value {
        self.client.get("/api/crypto/wallet").send().await.json()
    }

    async fn scalar_decimal(&self, sql: &str, id: i64) -> Option<Decimal> {
        picsou::db::query_scalar(sql)
            .bind(id)
            .fetch_optional(&self.app.state.db)
            .await
            .expect("query")
    }

    async fn holdings(&self, account_id: i64) -> Vec<(String, Decimal)> {
        picsou::db::query_as(
            "SELECT ticker, quantity FROM account_holding WHERE account_id = $1 ORDER BY ticker",
        )
        .bind(account_id)
        .fetch_all(&self.app.state.db)
        .await
        .expect("holdings")
    }

    async fn snapshot(&self, account_id: i64) -> Option<Decimal> {
        picsou::db::query_scalar(
            "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
        )
        .bind(account_id)
        .bind(self.app.state.clock.today())
        .fetch_optional(&self.app.state.db)
        .await
        .expect("snapshot")
    }

    async fn account_count(&self) -> i64 {
        picsou::db::query_scalar("SELECT count(*) FROM account WHERE member_id = $1")
            .bind(self.member_id)
            .fetch_one(&self.app.state.db)
            .await
            .expect("count")
    }

    /// Every EVM network answers: the given natives (wei, hex) and tokens (contract, raw hex),
    /// zero for everything else.
    async fn evm(&self, natives: &[(&str, &str)], tokens: &[(&str, &str, &str)]) {
        for (network, wei) in natives {
            Mock::given(method("POST"))
                .and(path(format!("/evm/{network}")))
                .and(body_partial_json(json!({"method": "eth_getBalance"})))
                .respond_with(rpc_result(json!(wei)))
                .with_priority(1)
                .mount(&self.chain)
                .await;
        }
        for (network, contract, raw) in tokens {
            Mock::given(method("POST"))
                .and(path(format!("/evm/{network}")))
                .and(body_partial_json(
                    json!({"method": "eth_call", "params": [{"to": contract}]}),
                ))
                .respond_with(rpc_result(json!(raw)))
                .with_priority(1)
                .mount(&self.chain)
                .await;
        }
        Mock::given(method("POST"))
            .and(path_regex("^/evm/"))
            .and(body_partial_json(json!({"method": "eth_getBalance"})))
            .respond_with(rpc_result(json!("0x0")))
            .with_priority(5)
            .mount(&self.chain)
            .await;
        Mock::given(method("POST"))
            .and(path_regex("^/evm/"))
            .and(body_partial_json(json!({"method": "eth_call"})))
            .respond_with(rpc_result(json!(format!("0x{}", "0".repeat(64)))))
            .with_priority(5)
            .mount(&self.chain)
            .await;
    }
}

fn rpc_result(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"jsonrpc": "2.0", "id": 1, "result": result}))
}

fn rpc_error() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32000, "message": "header not found"}}))
}

/// coin amount in wei, as the hex an RPC returns.
fn wei(coins_e18: u128) -> String {
    format!("0x{coins_e18:x}")
}

fn sync_failed(chain: &str) -> String {
    format!("Could not sync your {chain} wallet. Please try again later.")
}

#[tokio::test]
async fn evm_wallet_fans_out_aggregates_by_symbol_and_rounds_each_line_half_up() {
    let h = Harness::new().await;
    h.evm(
        &[
            ("ethereum", &wei(1_500_000_000_000_000_000)),
            ("arbitrum", &wei(250_000_000_000_000_000)),
            ("bnb", &wei(2_000_000_000_000_000_000)),
        ],
        &[
            ("ethereum", USDC_ETH, "0x5f5e100"),
            ("base", USDC_BASE, "0x2faf080"),
        ],
    )
    .await;
    // 1.75 ETH x 2000.123 = 3500.21525 -> 3500.22; 150 USDC x 0.9 = 135.00; 2 BNB = 600.00.
    h.prices(&[("ETH", "2000.123"), ("USDC", "0.9"), ("BNB", "300")]);

    let response = h
        .add("EVM", &format!("  {EVM_ADDRESS}  "), Some("  Ledger  "))
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let account = response.json();
    assert_eq!(account["currentBalance"], num("4235.22"));
    assert_eq!(account["name"], "Ledger");
    assert_eq!(account["type"], "CRYPTO");
    assert_eq!(account["provider"], "ETH");
    assert_eq!(account["currency"], "EUR");
    assert_eq!(account["color"], "#f59e0b");
    assert_eq!(account["logoKey"], wallets::DEFAULT_LOGO_KEY);
    assert_eq!(account["isManual"], false);
    assert_eq!(account["hidden"], false);
    assert_eq!(account["listCollapsed"], false);
    assert!(
        account.get("ticker").is_none(),
        "no ticker: the balance is already EUR"
    );

    let id = account["id"].as_i64().unwrap();
    assert_eq!(
        h.holdings(id).await,
        vec![
            ("BNB".into(), d("2")),
            ("ETH".into(), d("1.75")),
            ("USDC".into(), d("150"))
        ]
    );
    assert_eq!(h.snapshot(id).await, Some(d("4235.22")));
    let external: Option<String> =
        picsou::db::query_scalar("SELECT external_account_id FROM account WHERE id = $1")
            .bind(id)
            .fetch_one(&h.app.state.db)
            .await
            .unwrap();
    let list = h.wallets().await;
    assert_eq!(external, Some(format!("wallet_evm_{}", list[0]["id"])));
    assert_eq!(list[0]["address"], EVM_ADDRESS, "stored trimmed");
    assert_eq!(list[0]["label"], "Ledger");
    assert_eq!(list[0]["chain"], "EVM");
    assert!(list[0]["lastSyncedAt"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn a_native_failure_on_any_network_fails_the_sync_and_persists_nothing() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .and(path("/evm/polygon"))
        .and(body_partial_json(json!({"method": "eth_getBalance"})))
        .respond_with(rpc_error())
        .with_priority(1)
        .mount(&h.chain)
        .await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);

    let response = h.add("EVM", EVM_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("EVM"));
    assert_eq!(h.wallets().await, json!([]), "the insert rolled back");
    assert_eq!(h.account_count().await, 0);
}

#[tokio::test]
async fn a_failing_token_is_skipped_without_dropping_the_native_or_other_tokens() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .and(path("/evm/ethereum"))
        .and(body_partial_json(
            json!({"method": "eth_call", "params": [{"to": USDT_ETH}]}),
        ))
        .respond_with(rpc_error())
        .with_priority(1)
        .mount(&h.chain)
        .await;
    h.evm(
        &[("ethereum", &wei(1_000_000_000_000_000_000))],
        &[("ethereum", USDC_ETH, "0xf4240")],
    )
    .await;
    h.prices(&[("ETH", "2000"), ("USDC", "1"), ("USDT", "1")]);

    let response = h.add("EVM", EVM_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["currentBalance"], num("2001.00"));
    assert_eq!(response.json()["name"], "EVM Wallet");
}

#[tokio::test]
async fn a_transient_transport_failure_is_retried() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .and(path("/evm/optimism"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&h.chain)
        .await;
    h.evm(&[("optimism", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);

    let response = h.add("EVM", EVM_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["currentBalance"], num("2000.00"));
}

#[tokio::test]
async fn holding_assets_none_of_which_can_be_priced_fails_instead_of_recording_zero() {
    // The default seam: no price provider, so only EUR would be priced.
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;

    let response = h.add("EVM", EVM_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("EVM"));
    assert_eq!(h.account_count().await, 0);
}

#[tokio::test]
async fn an_empty_wallet_syncs_to_zero_without_any_price() {
    let h = Harness::new().await;
    h.evm(&[], &[]).await;

    let response = h.add("EVM", EVM_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let account = response.json();
    assert_eq!(account["currentBalance"], num("0"));
    let id = account["id"].as_i64().unwrap();
    assert_eq!(h.snapshot(id).await, Some(d("0")));
    assert!(h.holdings(id).await.is_empty());
}

#[tokio::test]
async fn a_partial_price_outage_records_the_partial_total_and_keeps_the_unpriced_holding() {
    let h = Harness::new().await;
    h.evm(
        &[("ethereum", &wei(1_000_000_000_000_000_000))],
        &[("ethereum", USDC_ETH, "0x2faf080")],
    )
    .await;
    h.prices(&[("ETH", "2000"), ("USDC", "1")]);
    let account = h.add("EVM", EVM_ADDRESS, None).await.json();
    let id = account["id"].as_i64().unwrap();
    let wallet = h.wallets().await[0]["id"].as_i64().unwrap();

    h.prices(&[("ETH", "2100")]);
    let response = h
        .client
        .post(&format!("/api/crypto/wallet/{wallet}/sync"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["currentBalance"], num("2100.00"));
    assert_eq!(h.snapshot(id).await, Some(d("2100.00")));
    assert_eq!(
        h.holdings(id).await,
        vec![("ETH".into(), d("1")), ("USDC".into(), d("50"))]
    );
    let cost: Option<Decimal> = h
        .scalar_decimal(
            "SELECT average_buy_in FROM account_holding WHERE account_id = $1 AND ticker = 'ETH'",
            id,
        )
        .await;
    assert_eq!(
        cost,
        Some(d("2000")),
        "the first sync's price stays the cost basis"
    );
}

#[tokio::test]
async fn a_token_no_longer_held_is_pruned() {
    let h = Harness::new().await;
    h.evm(
        &[("ethereum", &wei(1_000_000_000_000_000_000))],
        &[("ethereum", USDC_ETH, "0x2faf080")],
    )
    .await;
    h.prices(&[("ETH", "2000"), ("USDC", "1")]);
    let id = h.add("EVM", EVM_ADDRESS, None).await.json()["id"]
        .as_i64()
        .unwrap();
    let wallet = h.wallets().await[0]["id"].as_i64().unwrap();

    h.chain.reset().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    let response = h
        .client
        .post(&format!("/api/crypto/wallet/{wallet}/sync"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(h.holdings(id).await, vec![("ETH".into(), d("1"))]);
}

/// The stake accounts the wallet can withdraw from, by their lamports.
async fn solana_stakes(h: &Harness, address: &str, stakes: &[i64]) {
    let accounts: Vec<Value> = stakes
        .iter()
        .map(|lamports| json!({"pubkey": SOL_STAKE, "account": {"lamports": lamports}}))
        .collect();
    Mock::given(method("POST"))
        .and(path("/solana"))
        .and(body_partial_json(json!({
            "method": "getProgramAccounts",
            "params": ["Stake11111111111111111111111111111111111111", {
                "filters": [{"memcmp": {"offset": 44, "bytes": address}}]
            }]
        })))
        .respond_with(rpc_result(json!(accounts)))
        .with_priority(if stakes.is_empty() { 5 } else { 4 })
        .mount(&h.chain)
        .await;
}

async fn solana(h: &Harness, token_accounts: Value) {
    solana_stakes(h, SOL_ADDRESS, &[]).await;
    Mock::given(method("POST"))
        .and(path("/solana"))
        .and(body_partial_json(json!({"method": "getBalance"})))
        .respond_with(rpc_result(
            json!({"context": {"slot": 1}, "value": 1_000_000_000}),
        ))
        .mount(&h.chain)
        .await;
    Mock::given(method("POST"))
        .and(path("/solana"))
        .and(body_partial_json(
            json!({"method": "getTokenAccountsByOwner"}),
        ))
        .respond_with(rpc_result(json!({"value": token_accounts})))
        .mount(&h.chain)
        .await;
}

fn spl(mint: &str, amount: Value) -> Value {
    json!({"account": {"data": {"parsed": {"info": {"mint": mint, "tokenAmount": {"uiAmountString": amount}}}}}})
}

#[tokio::test]
async fn solana_keeps_known_tokens_and_skips_unknown_mints_and_corrupt_amounts() {
    let h = Harness::new().await;
    solana(
        &h,
        json!([
            spl(
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                json!("12.5")
            ),
            spl(
                "UnknownMint111111111111111111111111111111111",
                json!("1000")
            ),
            spl(
                "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",
                json!("not-a-number")
            ),
        ]),
    )
    .await;
    // 1 SOL x 0.125 rounds half up to 0.13; 12.5 USDC = 12.50.
    h.prices(&[("SOL", "0.125"), ("USDC", "1")]);

    let response = h.add("SOLANA", SOL_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let account = response.json();
    assert_eq!(account["currentBalance"], num("12.63"));
    assert_eq!(account["provider"], "SOL");
    assert_eq!(account["name"], "SOLANA Wallet");
    let id = account["id"].as_i64().unwrap();
    assert_eq!(
        h.holdings(id).await,
        vec![("SOL".into(), d("1")), ("USDC".into(), d("12.5"))]
    );
}

#[tokio::test]
async fn solana_aggregates_multiple_token_accounts_for_the_same_mint() {
    let h = Harness::new().await;
    solana(
        &h,
        json!([
            spl("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", json!("100")),
            spl("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", json!("25")),
            spl("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", json!("50")),
        ]),
    )
    .await;
    h.prices(&[("SOL", "100"), ("USDC", "0.9"), ("USDT", "1")]);

    let response = h.add("SOLANA", SOL_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let account = response.json();
    assert_eq!(account["currentBalance"], num("260.00"));
    let id = account["id"].as_i64().unwrap();
    assert_eq!(
        h.holdings(id).await,
        vec![
            ("SOL".into(), d("1")),
            ("USDC".into(), d("150")),
            ("USDT".into(), d("25")),
        ]
    );
}

#[tokio::test]
async fn a_solana_token_rpc_error_fails_the_whole_sync() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .and(path("/solana"))
        .and(body_partial_json(
            json!({"method": "getTokenAccountsByOwner"}),
        ))
        .respond_with(rpc_error())
        .with_priority(1)
        .mount(&h.chain)
        .await;
    solana(&h, json!([])).await;
    h.prices(&[("SOL", "100")]);

    let response = h.add("SOLANA", SOL_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("SOLANA"));
}

#[tokio::test]
async fn sol_staked_natively_counts_with_the_liquid_sol() {
    let h = Harness::new().await;
    solana(&h, json!([])).await;
    solana_stakes(&h, SOL_ADDRESS, &[2_500_000_000, 500_000_000]).await;
    h.prices(&[("SOL", "100")]);

    let response = h.add("SOLANA", SOL_ADDRESS, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let account = response.json();
    assert_eq!(account["currentBalance"], num("400.00"));
    let id = account["id"].as_i64().unwrap();
    assert_eq!(h.holdings(id).await, vec![("SOL".into(), d("4"))]);
}

#[tokio::test]
async fn stake_accounts_that_cannot_be_read_fail_the_sync() {
    for answer in [
        rpc_error(),
        rpc_result(json!([{"account": {"lamports": null}}])),
    ] {
        let h = Harness::new().await;
        Mock::given(method("POST"))
            .and(path("/solana"))
            .and(body_partial_json(json!({"method": "getProgramAccounts"})))
            .respond_with(answer)
            .with_priority(1)
            .mount(&h.chain)
            .await;
        solana(&h, json!([])).await;
        h.prices(&[("SOL", "100")]);

        let response = h.add("SOLANA", SOL_ADDRESS, None).await;
        assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.json()["detail"], sync_failed("SOLANA"));
    }
}

fn esplora(funded: i64, spent: i64, tx_count: i64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "chain_stats": {"funded_txo_sum": funded, "spent_txo_sum": spent, "tx_count": tx_count}
    }))
}

#[tokio::test]
async fn the_database_stays_writable_while_the_rate_of_an_edited_account_currency_is_asked() {
    // The member set the account of an empty wallet to USD: with no holding, the sync values its
    // balance in that currency, and asks the rate before its transaction opens.
    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [0.9]}]}
        }], "error": null}
    })));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let h = Harness::with_env(&[("YAHOO_FINANCE_BASE_URL", yahoo.uri())]).await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(esplora(0, 0, 0))
        .mount(&h.chain)
        .await;
    let added = h.add("BITCOIN", BIP84_RECEIVE_0, None).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text());
    let account_id = added.json()["id"].as_i64().unwrap();
    picsou::db::query("UPDATE account SET currency = 'USD' WHERE id = $1")
        .bind(account_id)
        .execute(&h.app.state.db)
        .await
        .expect("currency edited");
    let wallet_id = h.wallets().await[0]["id"].as_i64().unwrap();

    let response = stays_writable_while(
        &h.app.state.db,
        &asked,
        h.client
            .post(&format!("/api/crypto/wallet/{wallet_id}/sync"))
            .send(),
    )
    .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
}

#[tokio::test]
async fn a_bitcoin_address_reads_its_confirmed_balance() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(esplora(150_000_000, 25_000_000, 3))
        .mount(&h.chain)
        .await;
    h.prices(&[("BTC", "60000")]);

    let response = h.add("BITCOIN", BIP84_RECEIVE_0, Some("Cold")).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["currentBalance"], num("75000.00"));
    let id = response.json()["id"].as_i64().unwrap();
    assert_eq!(h.holdings(id).await, vec![("BTC".into(), d("1.25"))]);
}

#[tokio::test]
async fn a_zpub_scans_both_chains_until_the_gap_limit() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(esplora(10_000_000, 0, 1))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_CHANGE_0}")))
        .respond_with(esplora(5_000_000, 0, 1))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/address/[^/]+$"))
        .respond_with(esplora(0, 0, 0))
        .with_priority(5)
        .expect(40)
        .mount(&h.chain)
        .await;
    h.prices(&[("BTC", "60000")]);

    let response = h.add("BITCOIN", BIP84_ZPUB, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(
        response.json()["currentBalance"],
        num("9000.00"),
        "0.15 BTC"
    );
}

#[tokio::test]
async fn an_undecodable_bitcoin_key_fails_without_calling_the_explorer() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .respond_with(esplora(0, 0, 0))
        .expect(0)
        .mount(&h.chain)
        .await;
    let response = h.add("BITCOIN", "xpub-not-a-real-key", None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("BITCOIN"));
}

#[tokio::test]
async fn an_explorer_outage_is_a_failed_sync_not_a_zero_balance() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&h.chain)
        .await;
    h.prices(&[("BTC", "60000")]);
    let response = h.add("BITCOIN", BIP84_ZPUB, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn an_overflowing_bitcoin_satoshi_sum_fails_the_sync_instead_of_panicking() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(esplora(i64::MAX, 0, 1))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_CHANGE_0}")))
        .respond_with(esplora(1, 0, 1))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/address/"))
        .respond_with(esplora(0, 0, 0))
        .with_priority(5)
        .mount(&h.chain)
        .await;
    h.prices(&[("BTC", "60000")]);

    let response = h.add("BITCOIN", BIP84_ZPUB, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("BITCOIN"));
    assert_eq!(h.wallets().await, json!([]));
}

#[tokio::test]
async fn oversized_wallet_rpc_response_fails_the_sync() {
    let h = Harness::new().await;
    let body = format!(
        "{}{}",
        r#"{"chain_stats":{"funded_txo_sum":100000000,"spent_txo_sum":0,"tx_count":1}}"#,
        " ".repeat(256 * 1024)
    );
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(&h.chain)
        .await;
    h.prices(&[("BTC", "60000")]);

    let response = h.add("BITCOIN", BIP84_RECEIVE_0, None).await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.json()["detail"], sync_failed("BITCOIN"));
    assert_eq!(h.wallets().await, json!([]));
}

#[tokio::test]
async fn input_is_checked_before_anything_is_stored_or_called() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .respond_with(rpc_result(json!("0x0")))
        .expect(0)
        .mount(&h.chain)
        .await;

    let cases = [
        (
            json!({"address": EVM_ADDRESS}),
            "A wallet chain is required",
        ),
        (
            json!({"chain": "SOLANA", "address": "   "}),
            "A wallet address is required",
        ),
        (
            json!({"chain": "BITCOIN", "address": "x".repeat(201)}),
            "Wallet address is too long (201 characters, maximum 200)",
        ),
        (
            json!({"chain": "EVM", "address": "0xnope"}),
            "Invalid EVM address '0xnope' (expected 0x followed by 40 hex characters)",
        ),
        (
            json!({"chain": 1, "address": "0xnope"}),
            "Invalid EVM address '0xnope' (expected 0x followed by 40 hex characters)",
        ),
        (
            json!({"chain": "DOGE", "address": "D1"}),
            "Failed to read request",
        ),
    ];
    for (body, detail) in cases {
        let response = h.client.post("/api/crypto/wallet").json(&body).send().await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(response.json()["detail"], detail, "{body}");
    }
    assert_eq!(h.wallets().await, json!([]));
}

async fn insert_wallet(h: &Harness, member_id: i64, chain: &str, address: &str) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO wallet_address (member_id, chain, address) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(member_id)
    .bind(chain)
    .bind(address)
    .fetch_one(&h.app.state.db)
    .await
    .expect("wallet")
}

#[tokio::test]
async fn another_members_wallet_can_be_neither_listed_synced_nor_removed() {
    let h = Harness::new().await;
    let (_, other) = h.app.create_member("sam", "password-1234").await;
    let theirs = insert_wallet(&h, other, "EVM", EVM_ADDRESS).await;

    assert_eq!(h.wallets().await, json!([]));
    let sync = h
        .client
        .post(&format!("/api/crypto/wallet/{theirs}/sync"))
        .send()
        .await;
    assert_eq!(sync.status, StatusCode::NOT_FOUND);
    assert_eq!(sync.json()["detail"], "Wallet not found");
    let delete = h
        .client
        .delete(&format!("/api/crypto/wallet/{theirs}"))
        .send()
        .await;
    assert_eq!(delete.status, StatusCode::NOT_FOUND);

    let sam = h.app.login("sam", "password-1234").await;
    let listed = sam.get("/api/crypto/wallet").send().await.json();
    assert_eq!(listed[0]["id"], json!(theirs));
    assert!(listed[0].get("label").is_none() && listed[0].get("lastSyncedAt").is_none());
}

#[tokio::test]
async fn removing_a_wallet_soft_deletes_its_account_and_keeps_its_history() {
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);
    let id = h.add("EVM", EVM_ADDRESS, None).await.json()["id"]
        .as_i64()
        .unwrap();
    let wallet = h.wallets().await[0]["id"].as_i64().unwrap();

    let response = h
        .client
        .delete(&format!("/api/crypto/wallet/{wallet}"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert!(response.body.is_empty());
    assert_eq!(h.wallets().await, json!([]));
    let deleted: bool =
        picsou::db::query_scalar("SELECT deleted_at IS NOT NULL FROM account WHERE id = $1")
            .bind(id)
            .fetch_one(&h.app.state.db)
            .await
            .unwrap();
    assert!(deleted);
    assert_eq!(h.snapshot(id).await, Some(d("2000.00")), "history survives");
}

#[tokio::test]
async fn a_wallet_whose_account_was_deleted_is_never_resurrected() {
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);
    let wallet = insert_wallet(&h, h.member_id, "EVM", EVM_ADDRESS).await;
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, currency, current_balance, external_account_id, is_manual, color, \
         hidden, deleted_at, created_at, updated_at) \
         VALUES ($1, 'Old', 'CRYPTO', 'EUR', 0, $2, false, '#f59e0b', false, now(), now(), now())",
    )
    .bind(h.member_id)
    .bind(format!("wallet_evm_{wallet}"))
    .execute(&h.app.state.db)
    .await
    .unwrap();

    let response = h
        .client
        .post(&format!("/api/crypto/wallet/{wallet}/sync"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        response.json()["detail"],
        "This wallet's account was deleted. Remove the wallet from Sync -> Wallets to stop tracking it."
    );
    let summary = wallets::resync_all(&h.app.state, h.member_id)
        .await
        .unwrap();
    assert_eq!(
        (summary.total, summary.succeeded, summary.failed.len()),
        (1, 0, 0),
        "a skip, not a failure"
    );
    assert_eq!(h.account_count().await, 1, "no new account");
}

#[tokio::test]
async fn resync_all_reports_the_failed_chain_and_syncs_the_others() {
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);
    insert_wallet(&h, h.member_id, "EVM", EVM_ADDRESS).await;
    insert_wallet(&h, h.member_id, "BITCOIN", "xpub-not-a-real-key").await;

    let summary = wallets::resync_all(&h.app.state, h.member_id)
        .await
        .unwrap();
    assert_eq!(summary.total, 2);
    assert_eq!(summary.succeeded, 1);
    assert_eq!(summary.failed, vec![Chain::Bitcoin]);
    let empty = wallets::resync_all(&h.app.state, h.member_id + 1000)
        .await
        .unwrap();
    assert_eq!((empty.total, empty.succeeded), (0, 0));
}

#[tokio::test]
async fn a_resync_keeps_the_account_name_and_the_logo_the_user_picked() {
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);
    let id = h.add("EVM", EVM_ADDRESS, Some("Hot")).await.json()["id"]
        .as_i64()
        .unwrap();
    picsou::db::query(
        "UPDATE account SET name = 'Renamed', logo_key = 'ledger', ticker = 'ETH' WHERE id = $1",
    )
    .bind(id)
    .execute(&h.app.state.db)
    .await
    .unwrap();
    let wallet = h.wallets().await[0]["id"].as_i64().unwrap();

    h.prices(&[("ETH", "3000")]);
    let account = h
        .client
        .post(&format!("/api/crypto/wallet/{wallet}/sync"))
        .send()
        .await
        .json();
    assert_eq!(account["id"], json!(id));
    assert_eq!(account["name"], "Renamed");
    assert_eq!(account["logoKey"], "ledger");
    assert!(account.get("ticker").is_none(), "a sync clears the ticker");
    assert_eq!(account["currentBalance"], num("3000.00"));
}

#[tokio::test]
async fn wallet_add_and_sync_with_live_price_service_do_not_deadlock_sqlite() {
    let chain = MockServer::start().await;
    let coingecko = MockServer::start().await;
    let yahoo = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/simple/price"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(r#"{"ethereum":{"eur":2500.5}}"#, "application/json"),
        )
        .mount(&coingecko)
        .await;

    Mock::given(method("POST"))
        .and(path("/evm/ethereum"))
        .and(body_partial_json(json!({"method": "eth_getBalance"})))
        .respond_with(rpc_result(json!(wei(2_000_000_000_000_000_000))))
        .with_priority(1)
        .mount(&chain)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/evm/"))
        .and(body_partial_json(json!({"method": "eth_getBalance"})))
        .respond_with(rpc_result(json!("0x0")))
        .with_priority(5)
        .mount(&chain)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/evm/"))
        .and(body_partial_json(json!({"method": "eth_call"})))
        .respond_with(rpc_result(json!(format!("0x{}", "0".repeat(64)))))
        .with_priority(5)
        .mount(&chain)
        .await;

    // Do NOT override `set_prices`: exercise the real production MarketWalletPrices ->
    // PriceService::refresh_prices -> price_snapshot upsert path.
    let mut builder = TestApp::builder()
        .with_admin()
        .env("COINGECKO_BASE_URL", coingecko.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BITCOIN_API_URL", chain.uri())
        .env("SOLANA_RPC_URL", format!("{}/solana", chain.uri()));
    for (key, name) in NETWORKS {
        builder = builder.env(key, format!("{}/evm/{name}", chain.uri()));
    }
    let app = builder.spawn().await;
    let (_, _member_id) = app.create_member("alex", "password-1234").await;
    let client = app.login("alex", "password-1234").await;

    let add_resp = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        client
            .post("/api/crypto/wallet")
            .json(&json!({"chain": "EVM", "address": EVM_ADDRESS, "label": "LivePrice"}))
            .send(),
    )
    .await
    .expect("wallet add must not deadlock SQLite writer_gate");
    assert_eq!(add_resp.status, StatusCode::OK, "{}", add_resp.text());
    let added = add_resp.json();
    assert_eq!(added["currentBalance"], num("5001.00"));

    // Verify PriceService persisted the live ETH price into price_snapshot.
    let recorded_eth: Option<Decimal> = picsou::db::query_scalar(
        "SELECT price_eur FROM price_snapshot WHERE ticker = 'ETH' AND date = $1",
    )
    .bind(app.state.clock.today())
    .fetch_optional(&app.state.db)
    .await
    .expect("query price_snapshot");
    assert_eq!(recorded_eth, Some(d("2500.5")));

    // Clear PriceService cache so the follow-up sync also hits CoinGecko + writes price_snapshot.
    app.state.market.prices().clear_cache();
    let wallets = client.get("/api/crypto/wallet").send().await.json();
    let wallet_id = wallets[0]["id"].as_i64().unwrap();

    let sync_resp = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        client
            .post(&format!("/api/crypto/wallet/{wallet_id}/sync"))
            .send(),
    )
    .await
    .expect("wallet sync must not deadlock SQLite writer_gate");
    assert_eq!(sync_resp.status, StatusCode::OK, "{}", sync_resp.text());
    assert_eq!(sync_resp.json()["currentBalance"], num("5001.00"));
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone() {
    let h = Harness::new().await;
    h.evm(&[("ethereum", &wei(1_000_000_000_000_000_000))], &[])
        .await;
    h.prices(&[("ETH", "2000")]);
    h.add("EVM", EVM_ADDRESS, None).await;
    let wallet = h.wallets().await[0]["id"].as_i64().unwrap();
    let external_id = format!("wallet_evm_{wallet}");
    keep_by_hand(&h.app, &h.client, &external_id).await;

    let response = h
        .client
        .post(&format!("/api/crypto/wallet/{wallet}/sync"))
        .send()
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    assert_eq!(response.json()["type"], "PEER_LOAN");
    assert_left_alone(&h.app, &external_id).await;
}

// On-chain history. The clock is 2026-01-15.

const CLOSES: [(u32, &str); 5] = [
    (10, "50000"),
    (12, "55000"),
    (13, "56000"),
    (14, "57000"),
    (15, "60000"),
];

fn jan(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, day).expect("a January day")
}

fn txid(n: u32) -> String {
    format!("{n:064x}")
}

fn output(address: &str, value: i64) -> Value {
    json!({"scriptpubkey_address": address, "value": value})
}

/// A transaction confirmed at noon UTC of a January day, spending the given outputs.
fn chain_tx(n: u32, day: u32, fee: i64, spent: &[Value], paid: &[Value]) -> Value {
    let time = 1_768_478_400_i64 - i64::from(15 - day) * 86_400;
    let vin: Vec<Value> = spent.iter().map(|o| json!({"prevout": o})).collect();
    json!({
        "txid": txid(n), "fee": fee, "vin": vin, "vout": paid,
        "status": {"confirmed": true, "block_height": 900_000 + n, "block_time": time}
    })
}

/// 0.01 BTC received on the 10th.
fn receipt() -> Value {
    chain_tx(
        1,
        10,
        500,
        &[output("bc1qother", 1_000_500)],
        &[output(BIP84_RECEIVE_0, 1_000_000)],
    )
}

/// 0.0031 BTC out on the 12th, the change coming back.
fn payment() -> Value {
    chain_tx(
        2,
        12,
        10_000,
        &[output(BIP84_RECEIVE_0, 1_000_000)],
        &[
            output("bc1qother", 300_000),
            output(BIP84_RECEIVE_0, 690_000),
        ],
    )
}

async fn explorer(h: &Harness, address: &str, balance: i64, txs: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{address}")))
        .respond_with(esplora(balance, 0, 1))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{address}/txs/chain")))
        .respond_with(ResponseTemplate::new(200).set_body_json(Value::Array(txs)))
        .with_priority(1)
        .mount(&h.chain)
        .await;
}

async fn add_bitcoin(h: &Harness, address: &str) -> i64 {
    let response = h.add("BITCOIN", address, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    response.json()["id"].as_i64().unwrap()
}

async fn resync(h: &Harness) {
    let id = h.wallets().await[0]["id"].as_i64().unwrap();
    let response = h
        .client
        .post(&format!("/api/crypto/wallet/{id}/sync"))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
}

async fn kinds(h: &Harness, account_id: i64) -> Vec<(Option<String>, i64)> {
    picsou::db::query_as(
        "SELECT type, count(*) FROM \"transaction\" WHERE account_id = $1 GROUP BY type ORDER BY type",
    )
    .bind(account_id)
    .fetch_all(&h.app.state.db)
    .await
    .expect("kinds")
}

type Row = (NaiveDate, String, Decimal, Option<Decimal>);

async fn rows(h: &Harness, account_id: i64) -> Vec<Row> {
    picsou::db::query_as(
        "SELECT date, description, amount, fees FROM \"transaction\" \
         WHERE account_id = $1 ORDER BY date, external_id",
    )
    .bind(account_id)
    .fetch_all(&h.app.state.db)
    .await
    .expect("rows")
}

async fn history(h: &Harness, account_id: i64) -> Vec<(NaiveDate, Decimal, Decimal)> {
    picsou::db::query_as(
        "SELECT date, balance, invested_amount FROM balance_snapshot \
         WHERE account_id = $1 AND date < $2 ORDER BY date",
    )
    .bind(account_id)
    .bind(jan(15))
    .fetch_all(&h.app.state.db)
    .await
    .expect("history")
}

#[tokio::test]
async fn bitcoin_movements_are_imported_and_draw_the_past_days() {
    let h = Harness::new().await;
    explorer(&h, BIP84_RECEIVE_0, 690_000, vec![payment(), receipt()]).await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);

    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;

    assert_eq!(
        rows(&h, id).await,
        vec![
            (
                jan(10),
                "Bitcoin reçu : 0.01000000 BTC".into(),
                d("500"),
                None
            ),
            (
                jan(12),
                "Bitcoin envoyé : 0.00310000 BTC".into(),
                d("-170.5"),
                Some(d("5.5"))
            ),
        ]
    );
    let flags: Vec<(bool, bool, Option<String>)> = picsou::db::query_as(
        "SELECT budget_neutral, is_manual, tx_type FROM \"transaction\" WHERE account_id = $1",
    )
    .bind(id)
    .fetch_all(&h.app.state.db)
    .await
    .unwrap();
    assert!(flags.iter().all(|f| *f == (true, false, None)));
    assert_eq!(
        history(&h, id).await,
        vec![
            (jan(10), d("500"), d("500")),
            (jan(11), d("500"), d("500")),
            (jan(12), d("379.5"), d("379.5")),
            (jan(13), d("386.4"), d("386.4")),
            (jan(14), d("393.3"), d("393.3")),
        ]
    );
    assert_eq!(h.snapshot(id).await, Some(d("414")));
}

#[tokio::test]
async fn more_than_a_page_of_bitcoin_transactions_is_followed_once() {
    let h = Harness::new().await;
    let receive = |n| {
        chain_tx(
            n,
            10,
            100,
            &[output("bc1qother", 1_100)],
            &[output(BIP84_RECEIVE_0, 1_000)],
        )
    };
    explorer(&h, BIP84_RECEIVE_0, 26_000, (1..=25).map(receive).collect()).await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/address/{BIP84_RECEIVE_0}/txs/chain/{}",
            txid(25)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([receive(26)])))
        .mount(&h.chain)
        .await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);

    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;
    assert_eq!(rows(&h, id).await.len(), 26);
    resync(&h).await;
    assert_eq!(rows(&h, id).await.len(), 26);
}

#[tokio::test]
async fn a_zpubs_change_is_netted_and_a_shared_transaction_counted_once() {
    let h = Harness::new().await;
    let spend = chain_tx(
        2,
        12,
        10_000,
        &[output(BIP84_RECEIVE_0, 1_000_000)],
        &[output("bc1qother", 90_000), output(BIP84_CHANGE_0, 900_000)],
    );
    for (address, funded, spent, txs) in [
        (
            BIP84_RECEIVE_0,
            1_000_000,
            1_000_000,
            vec![spend.clone(), receipt()],
        ),
        (BIP84_CHANGE_0, 900_000, 0, vec![spend.clone()]),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/address/{address}")))
            .respond_with(esplora(funded, spent, 1))
            .with_priority(1)
            .mount(&h.chain)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/address/{address}/txs/chain")))
            .respond_with(ResponseTemplate::new(200).set_body_json(Value::Array(txs)))
            .mount(&h.chain)
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex("^/api/address/[^/]+$"))
        .respond_with(esplora(0, 0, 0))
        .mount(&h.chain)
        .await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);

    let id = add_bitcoin(&h, BIP84_ZPUB).await;

    let amounts: Vec<Decimal> = rows(&h, id).await.into_iter().map(|r| r.2).collect();
    assert_eq!(amounts, vec![d("500"), d("-55")]);
}

#[tokio::test]
async fn bitcoin_history_that_cannot_be_trusted_writes_nothing_and_keeps_the_sync() {
    // Transactions that do not add up to the balance, then an explorer failing on them.
    let h = Harness::new().await;
    explorer(&h, BIP84_RECEIVE_0, 5_000, vec![receipt()]).await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);
    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;
    assert!(rows(&h, id).await.is_empty());
    assert!(history(&h, id).await.is_empty());
    assert_eq!(h.snapshot(id).await, Some(d("3")));

    h.chain.reset().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}")))
        .respond_with(esplora(1_000_000, 0, 1))
        .mount(&h.chain)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/address/{BIP84_RECEIVE_0}/txs/chain")))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&h.chain)
        .await;
    resync(&h).await;
    assert!(rows(&h, id).await.is_empty());
    assert_eq!(h.snapshot(id).await, Some(d("600")));
}

#[tokio::test]
async fn a_bitcoin_day_without_a_price_is_retried_at_the_next_sync() {
    let h = Harness::new().await;
    explorer(&h, BIP84_RECEIVE_0, 690_000, vec![payment(), receipt()]).await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES[1..]);

    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;
    let days: Vec<NaiveDate> = rows(&h, id).await.into_iter().map(|r| r.0).collect();
    assert_eq!(days, vec![jan(12)]);
    assert_eq!(history(&h, id).await[0].0, jan(12));

    h.prices_with_history(&[("BTC", "60000")], &CLOSES);
    resync(&h).await;
    assert_eq!(rows(&h, id).await.len(), 2);
    assert_eq!(history(&h, id).await.len(), 5);
}

#[tokio::test]
async fn a_later_bitcoin_sync_adds_only_what_is_new_and_keeps_what_the_member_set() {
    let h = Harness::new().await;
    explorer(&h, BIP84_RECEIVE_0, 1_000_000, vec![receipt()]).await;
    h.prices_with_history(&[("BTC", "60000")], &[]);
    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, $3, $3, $4, 'MANUAL')",
    )
    .bind(id)
    .bind(jan(11))
    .bind(d("42"))
    .bind(h.app.state.clock.now())
    .execute(&h.app.state.db)
    .await
    .unwrap();
    picsou::db::query("UPDATE account_holding SET average_buy_in = $2 WHERE account_id = $1")
        .bind(id)
        .bind(d("40000"))
        .execute(&h.app.state.db)
        .await
        .unwrap();
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);
    resync(&h).await;
    assert_eq!(rows(&h, id).await.len(), 1);
    picsou::db::query(
        "UPDATE \"transaction\" SET description = 'Mine', category_manual = true WHERE account_id = $1",
    )
    .bind(id)
    .execute(&h.app.state.db)
    .await
    .unwrap();

    h.chain.reset().await;
    explorer(&h, BIP84_RECEIVE_0, 690_000, vec![payment(), receipt()]).await;
    resync(&h).await;

    let descriptions: Vec<String> = rows(&h, id).await.into_iter().map(|r| r.1).collect();
    assert_eq!(
        descriptions,
        vec!["Mine", "Bitcoin envoyé : 0.00310000 BTC"]
    );
    let drawn = history(&h, id).await;
    assert_eq!(drawn[1], (jan(11), d("42"), d("42")), "MANUAL untouched");
    assert_eq!(drawn[2], (jan(12), d("379.5"), d("379.5")), "redrawn");
    let average = h
        .scalar_decimal(
            "SELECT average_buy_in FROM account_holding WHERE account_id = $1",
            id,
        )
        .await;
    assert_eq!(average, Some(d("40000")));
}

#[tokio::test]
async fn a_bitcoin_spend_is_never_dated_before_the_coins_it_spends() {
    // The later block carries the earlier time, across midnight.
    let h = Harness::new().await;
    let funding = chain_tx(
        1,
        12,
        500,
        &[output("bc1qother", 1_000_500)],
        &[output(BIP84_RECEIVE_0, 1_000_000)],
    );
    let spend = chain_tx(
        2,
        10,
        10_000,
        &[output(BIP84_RECEIVE_0, 1_000_000)],
        &[output("bc1qother", 990_000)],
    );
    explorer(&h, BIP84_RECEIVE_0, 0, vec![spend, funding]).await;
    h.prices_with_history(&[("BTC", "60000")], &CLOSES);

    let id = add_bitcoin(&h, BIP84_RECEIVE_0).await;

    let days: Vec<NaiveDate> = rows(&h, id).await.into_iter().map(|r| r.0).collect();
    assert_eq!(days, vec![jan(12), jan(12)]);
    assert!(
        history(&h, id)
            .await
            .iter()
            .all(|(_, balance, _)| *balance == d("0"))
    );
}

// EVM and Solana history, read in the background after the sync answers.

const OWNER: &str = "0x52908400098527886e0f7030069857d2e4169ee7";
const EVERY_DAY: &[u32] = &[10, 11, 12, 13, 14, 15];
const ETH: i128 = 1_000_000_000_000_000_000;

/// What a block did to the wallet, on a given day of January.
#[derive(Clone, Default)]
struct Block {
    number: u64,
    day: u32,
    wei: i128,
    usdc: i128,
    zchf: i128,
    /// ZCHF put in savings, credited interest included.
    saved: i128,
    /// The gas and L1 data fees of the transaction the wallet signed there.
    signed: Option<(u64, u64)>,
}

/// An archive node knowing only these blocks.
#[derive(Clone)]
struct Archive {
    blocks: Vec<Block>,
    usdc: &'static str,
    /// The ZCHF contract and its savings module.
    zchf: (&'static str, &'static str),
    /// Every read of a state older than this block errors.
    broken_below: u64,
}

/// The savings module's answer: the amount saved, then three words about the rest.
fn savings(amount: i128) -> String {
    format!("0x{amount:064x}{}", "f".repeat(3 * 64))
}

fn noon(day: u32) -> i64 {
    1_768_478_400_i64 - i64::from(15 - day) * 86_400
}

impl Archive {
    fn answer(&self, method: &str, params: &Value) -> Option<Value> {
        let block = |v: &Value| u64::from_str_radix(&v.as_str()?[2..], 16).ok();
        let at = |n: u64| self.blocks.iter().filter(move |b| b.number <= n);
        let read_at = |v: &Value| block(v).filter(|n| *n >= self.broken_below);
        Some(match method {
            "eth_blockNumber" => json!("0x3ed"),
            "eth_getBalance" => {
                let n = read_at(&params[1])?;
                json!(format!("0x{:x}", at(n).map(|b| b.wei).sum::<i128>()))
            }
            "eth_getTransactionCount" => {
                let n = read_at(&params[1])?;
                let sent = at(n).filter(|b| b.signed.is_some()).count();
                json!(format!("0x{sent:x}"))
            }
            "eth_call" => {
                let n = read_at(&params[1])?;
                let to = params[0]["to"].as_str()?;
                if to == self.usdc {
                    json!(format!("0x{:064x}", at(n).map(|b| b.usdc).sum::<i128>()))
                } else if to == self.zchf.0 {
                    json!(format!("0x{:064x}", at(n).map(|b| b.zchf).sum::<i128>()))
                } else if to == self.zchf.1 {
                    json!(savings(at(n).map(|b| b.saved).sum::<i128>()))
                } else {
                    json!("0x")
                }
            }
            "eth_getBlockByNumber" => {
                let n = block(&params[0])?;
                let found = self.blocks.iter().find(|b| b.number == n)?;
                let txs: Vec<Value> = found
                    .signed
                    .iter()
                    .map(|_| json!({"from": OWNER, "hash": format!("0x{n:064x}")}))
                    .collect();
                json!({"timestamp": format!("0x{:x}", noon(found.day)), "transactions": txs})
            }
            "eth_getTransactionReceipt" => {
                let n = u64::from_str_radix(&params[0].as_str()?[2..], 16).ok()?;
                let (fee, l1) = self.blocks.iter().find(|b| b.number == n)?.signed?;
                json!({
                    "gasUsed": "0x1", "effectiveGasPrice": format!("0x{fee:x}"),
                    "l1Fee": format!("0x{l1:x}")
                })
            }
            _ => return None,
        })
    }
}

impl wiremock::Respond for Archive {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let calls: Vec<Value> = serde_json::from_slice(&request.body).expect("a batch");
        assert!(calls.len() <= 20, "at most 20 calls a batch");
        let answers: Vec<Value> = calls
            .iter()
            .map(|c| {
                let id = &c["id"];
                match self.answer(c["method"].as_str().unwrap(), &c["params"]) {
                    Some(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    None => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000}}),
                }
            })
            .collect();
        ResponseTemplate::new(200).set_body_json(answers)
    }
}

async fn archive(h: &Harness, network: &str, blocks: &[Block], broken_below: u64) {
    let (usdc, zchf) = if network == "base" {
        (USDC_BASE, ZCHF_BASE)
    } else {
        (USDC_ETH, ("none", "none"))
    };
    Mock::given(method("POST"))
        .and(path(format!("/history/{network}")))
        .respond_with(Archive {
            blocks: blocks.to_vec(),
            usdc,
            zchf,
            broken_below,
        })
        .mount(&h.chain)
        .await;
}

/// The balance sync and the archive of both history networks tell the same chain.
async fn evm_chain(h: &Harness, ethereum: &[Block], base: &[Block]) {
    h.chain.reset().await;
    let sum = |blocks: &[Block], f: fn(&Block) -> i128| blocks.iter().map(f).sum::<i128>();
    let eth_wei = wei(sum(ethereum, |b| b.wei) as u128);
    let base_wei = wei(sum(base, |b| b.wei) as u128);
    let usdc = |blocks: &[Block]| format!("0x{:064x}", sum(blocks, |b| b.usdc));
    let (eth_usdc, base_usdc) = (usdc(ethereum), usdc(base));
    h.evm(
        &[("ethereum", &eth_wei), ("base", &base_wei)],
        &[
            ("ethereum", USDC_ETH, &eth_usdc),
            ("base", USDC_BASE, &base_usdc),
        ],
    )
    .await;
    archive(h, "ethereum", ethereum, 0).await;
    archive(h, "base", base, 0).await;
}

async fn add_settled(h: &Harness, chain: &str, address: &str) -> i64 {
    let response = h.add(chain, address, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    h.settle().await;
    response.json()["id"].as_i64().unwrap()
}

async fn archive_calls(h: &Harness) -> usize {
    let requests = h.chain.received_requests().await.expect("recorded");
    requests
        .iter()
        .filter(|r| r.url.path().starts_with("/history/"))
        .count()
}

fn descriptions(rows: Vec<Row>) -> Vec<(NaiveDate, String, Decimal)> {
    let mut all: Vec<_> = rows.into_iter().map(|r| (r.0, r.1, r.2)).collect();
    all.sort();
    all
}

fn expected(rows: &[(u32, &str, &str)]) -> Vec<(NaiveDate, String, Decimal)> {
    let mut all: Vec<_> = rows
        .iter()
        .map(|(day, text, amount)| (jan(*day), (*text).to_owned(), d(amount)))
        .collect();
    all.sort();
    all
}

async fn balances(h: &Harness, account_id: i64) -> Vec<(NaiveDate, Decimal)> {
    let points = history(h, account_id).await;
    points.into_iter().map(|p| (p.0, p.1)).collect()
}

/// 1 ETH in on the 10th; 0.1 ETH out on the 12th, paying 0.001 of gas and 0.002 of L1 data.
fn base_blocks() -> Vec<Block> {
    vec![
        Block {
            number: 100,
            day: 10,
            wei: ETH,
            ..Block::default()
        },
        Block {
            number: 700,
            day: 12,
            wei: -ETH / 10 - 3 * ETH / 1000,
            signed: Some((1_000_000_000_000_000, 2_000_000_000_000_000)),
            ..Block::default()
        },
    ]
}

/// 100 USDC in on the 11th along with 0.5 ETH; 40 USDC out on the 13th.
fn ethereum_blocks() -> Vec<Block> {
    vec![
        Block {
            number: 300,
            day: 11,
            wei: ETH / 2,
            usdc: 100_000_000,
            ..Block::default()
        },
        Block {
            number: 900,
            day: 13,
            wei: -ETH / 1000,
            usdc: -40_000_000,
            signed: Some((1_000_000_000_000_000, 0)),
            ..Block::default()
        },
    ]
}

#[tokio::test]
async fn an_evm_wallet_imports_both_networks_then_only_searches_what_is_new() {
    let h = Harness::new().await;
    evm_chain(&h, &ethereum_blocks(), &base_blocks()).await;
    h.steady_prices(&[("ETH", "2000", EVERY_DAY), ("USDC", "0.9", EVERY_DAY)]);

    let id = add_settled(&h, "EVM", OWNER).await;

    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (10, "Base reçu : 1.00000000 ETH", "2000"),
            (11, "Ethereum reçu : 0.50000000 ETH", "1000"),
            (11, "Ethereum reçu : 100.00000000 USDC", "90"),
            (12, "Base envoyé : 0.10300000 ETH", "-206"),
            (13, "Frais de réseau Ethereum : 0.00100000 ETH", "-2"),
            (13, "Ethereum envoyé : 40.00000000 USDC", "-36"),
        ])
    );
    let l1: Vec<Option<Decimal>> = rows(&h, id)
        .await
        .into_iter()
        .filter(|r| r.1.starts_with("Base envoyé"))
        .map(|r| r.3)
        .collect();
    assert_eq!(l1, vec![Some(d("6"))], "gas and L1 data");
    let drawn = vec![
        (jan(10), d("2000")),
        (jan(11), d("3090")),
        (jan(12), d("2884")),
        (jan(13), d("2846")),
        (jan(14), d("2846")),
    ];
    assert_eq!(balances(&h, id).await, drawn);

    let first = archive_calls(&h).await;
    evm_chain(&h, &ethereum_blocks(), &base_blocks()).await;
    resync(&h).await;
    h.settle().await;
    let second = archive_calls(&h).await;
    // Per network: the head, the state at the last stored block and the state at the head.
    assert!(second <= 8 && second * 3 < first, "{first} then {second}");
    assert_eq!(rows(&h, id).await.len(), 6);
    assert_eq!(balances(&h, id).await, drawn);

    // A later receipt is found from the last stored block on.
    let mut base = base_blocks();
    base.push(Block {
        number: 950,
        day: 14,
        wei: ETH,
        ..Block::default()
    });
    evm_chain(&h, &ethereum_blocks(), &base).await;
    resync(&h).await;
    h.settle().await;
    assert_eq!(rows(&h, id).await.len(), 7);
}

#[tokio::test]
async fn frankencoins_put_in_savings_stay_in_the_wallet_with_the_interest_they_earn() {
    let h = Harness::new().await;
    // 100 ZCHF in on the 11th, all saved on the 12th; saving 0 more on the 13th credits 2.
    let step = |number, day, zchf: i128, saved: i128| Block {
        number,
        day,
        zchf: zchf * ETH,
        saved: saved * ETH,
        ..Block::default()
    };
    let base = [
        step(100, 11, 100, 0),
        step(500, 12, -100, 100),
        step(800, 13, 0, 2),
    ];
    evm_chain(&h, &[], &base).await;
    for (selector, answer) in [
        ("0x1f7cdd5f", savings(102 * ETH)),
        ("0x77267ec3", format!("0x{:064x}", ETH / 2)),
    ] {
        let data = format!("{selector}{:0>64}", OWNER[2..].to_ascii_lowercase());
        Mock::given(method("POST"))
            .and(path("/evm/base"))
            .and(body_partial_json(
                json!({"method": "eth_call", "params": [{"to": ZCHF_BASE.1, "data": data}]}),
            ))
            .respond_with(rpc_result(json!(answer)))
            .with_priority(1)
            .mount(&h.chain)
            .await;
    }
    h.steady_prices(&[("ZCHF", "1.1", EVERY_DAY)]);

    let id = add_settled(&h, "EVM", OWNER).await;

    let held: Decimal = picsou::db::query_scalar(
        "SELECT quantity FROM account_holding WHERE account_id = $1 AND ticker = 'ZCHF'",
    )
    .bind(id)
    .fetch_one(&h.app.state.db)
    .await
    .expect("holding");
    assert_eq!(
        held,
        d("102.5"),
        "saved, plus the interest not credited yet"
    );
    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (11, "Base reçu : 100.00000000 ZCHF", "110"),
            (13, "Base reçu : 2.00000000 ZCHF", "2.20"),
        ]),
        "a deposit is not a movement"
    );
    assert_eq!(
        balances(&h, id).await,
        vec![
            (jan(11), d("110")),
            (jan(12), d("110")),
            (jan(13), d("112.20")),
            (jan(14), d("112.20")),
        ]
    );
}

#[tokio::test]
async fn an_evm_read_that_fails_on_an_old_block_writes_nothing() {
    let h = Harness::new().await;
    h.evm(&[("base", &wei((ETH * 897 / 1000) as u128))], &[])
        .await;
    archive(&h, "ethereum", &[], 0).await;
    archive(&h, "base", &base_blocks(), 500).await;
    h.steady_prices(&[("ETH", "2000", EVERY_DAY)]);

    let id = add_settled(&h, "EVM", OWNER).await;

    assert!(rows(&h, id).await.is_empty());
    assert!(history(&h, id).await.is_empty());
    assert_eq!(h.snapshot(id).await, Some(d("1794")));
}

#[tokio::test]
async fn funds_on_a_network_without_history_keep_the_rows_but_draw_no_day() {
    let h = Harness::new().await;
    evm_chain(&h, &[], &base_blocks()).await;
    Mock::given(method("POST"))
        .and(path("/evm/polygon"))
        .and(body_partial_json(json!({"method": "eth_getBalance"})))
        .respond_with(rpc_result(json!(wei(1_000_000_000_000_000_000))))
        .with_priority(1)
        .mount(&h.chain)
        .await;
    h.steady_prices(&[("ETH", "2000", EVERY_DAY), ("POL", "1", EVERY_DAY)]);

    let id = add_settled(&h, "EVM", OWNER).await;

    assert_eq!(rows(&h, id).await.len(), 2);
    assert!(history(&h, id).await.is_empty());
}

#[tokio::test]
async fn a_day_holding_an_asset_without_a_price_is_not_drawn() {
    let h = Harness::new().await;
    // USDC in on the 1st of January, priced only from the 12th.
    let mut ethereum = ethereum_blocks();
    ethereum[0].day = 1;
    evm_chain(&h, &ethereum, &[]).await;
    let early: Vec<u32> = (1..=15).collect();
    h.steady_prices(&[("ETH", "2000", &early), ("USDC", "0.9", &[12, 13, 14])]);

    let id = add_settled(&h, "EVM", OWNER).await;

    let days: Vec<NaiveDate> = history(&h, id).await.into_iter().map(|p| p.0).collect();
    assert_eq!(days, vec![jan(12), jan(13), jan(14)]);
    assert_eq!(rows(&h, id).await.len(), 3, "the USDC receipt waits");
}

#[tokio::test]
async fn an_asset_whose_prices_are_down_holds_the_whole_import_back() {
    let h = Harness::new().await;
    // All the USDC leaves again: its movements leave no trace in the balances.
    let mut ethereum = ethereum_blocks();
    ethereum[1].usdc = -100_000_000;
    evm_chain(&h, &ethereum, &[]).await;
    h.steady_prices(&[("ETH", "2000", EVERY_DAY), ("USDC", "0.9", &[])]);

    let id = add_settled(&h, "EVM", OWNER).await;
    assert!(rows(&h, id).await.is_empty());
    assert!(history(&h, id).await.is_empty());

    h.steady_prices(&[("ETH", "2000", EVERY_DAY), ("USDC", "0.9", EVERY_DAY)]);
    resync(&h).await;
    h.settle().await;
    assert_eq!(rows(&h, id).await.len(), 4);
    assert_eq!(
        balances(&h, id).await,
        vec![
            (jan(11), d("1090")),
            (jan(12), d("1090")),
            (jan(13), d("998")),
            (jan(14), d("998")),
        ]
    );
}

const SOL_OWNER: &str = "So1anaTestAddress1111111111111111111111111";
const SOL_USDC_ACCOUNT: &str = "UsdcAccount111111111111111111111111111111";
const SOL_OTHER: &str = "0ther11111111111111111111111111111111111";
const SOL_STAKE: &str = "StakeAccount1111111111111111111111111111";
const JITO_TIPS: &str = "4R3gSG8BpU4t19KYj8CfnbtRpnT8gtk4dvTHxVRwc2r7";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const PSOL_MINT: &str = "pSo1f9nQXWgXibFtKf7NWYxb5enAM4qfP6UJSiXRQfL";

/// A transaction of a January day: the wallet's lamports and its USDC account, before and after.
fn lamport_tx(day: u32, keys: &[&str], sol: (i64, i64), usdc: Option<(i64, i64)>) -> Value {
    let at = |wanted: &str| keys.iter().position(|k| *k == wanted);
    let mut pre = vec![0_i64; keys.len()];
    let mut post = pre.clone();
    if let Some(owner) = at(SOL_OWNER) {
        (pre[owner], post[owner]) = sol;
    }
    let balance = |amount: i64| {
        json!([{
            "accountIndex": at(SOL_USDC_ACCOUNT),
            "mint": USDC_MINT, "owner": SOL_OWNER,
            "uiTokenAmount": {"amount": amount.to_string(), "decimals": 6}
        }])
    };
    let keys: Vec<Value> = keys.iter().map(|k| json!({"pubkey": k})).collect();
    json!({
        "slot": day, "blockTime": noon(day),
        "transaction": {"message": {"accountKeys": keys}},
        "meta": {
            "fee": 5_000, "preBalances": pre, "postBalances": post,
            "preTokenBalances": usdc.map(|u| balance(u.0)),
            "postTokenBalances": usdc.map(|u| balance(u.1))
        }
    })
}

/// A node where the wallet's USDC account is closed: only the wallet's own history names it.
async fn solana_chain(
    h: &Harness,
    lamports: i64,
    listed: &[(&str, &[&str])],
    txs: &[(&str, Value)],
) {
    solana_chain_holding(h, lamports, json!([]), listed, txs).await;
}

async fn solana_chain_holding(
    h: &Harness,
    lamports: i64,
    token_accounts: Value,
    listed: &[(&str, &[&str])],
    txs: &[(&str, Value)],
) {
    h.chain.reset().await;
    solana_stakes(h, SOL_OWNER, &[]).await;
    let answer = |wanted: Value, result: Value| {
        Mock::given(method("POST"))
            .and(path("/solana"))
            .and(body_partial_json(wanted))
            .respond_with(rpc_result(result))
    };
    answer(json!({"method": "getBalance"}), json!({"value": lamports}))
        .mount(&h.chain)
        .await;
    answer(
        json!({"method": "getTokenAccountsByOwner"}),
        json!({"value": token_accounts}),
    )
    .mount(&h.chain)
    .await;
    for (account, signatures) in listed {
        let slot = |signature: &str| {
            let tx = txs.iter().find(|(known, _)| *known == signature);
            tx.map_or(json!(1), |(_, tx)| tx["slot"].clone())
        };
        let signatures: Vec<Value> = signatures
            .iter()
            .map(|s| json!({"signature": s, "slot": slot(s)}))
            .collect();
        answer(
            json!({"method": "getSignaturesForAddress", "params": [account]}),
            json!(signatures),
        )
        .mount(&h.chain)
        .await;
    }
    for (signature, tx) in txs {
        answer(
            json!({"method": "getTransaction", "params": [signature]}),
            tx.clone(),
        )
        .mount(&h.chain)
        .await;
    }
}

#[tokio::test]
async fn a_solana_wallet_imports_sol_fees_and_the_tokens_of_a_closed_account() {
    let h = Harness::new().await;
    let mut failed = lamport_tx(12, &[SOL_OWNER], (999_995_000, 999_990_000), None);
    failed["meta"]["err"] = json!({"InstructionError": [0, "Custom"]});
    let txs = [
        // Somebody else pays the fee of the receipt.
        (
            "received",
            lamport_tx(10, &[SOL_OTHER, SOL_OWNER], (0, 2_000_000_000), None),
        ),
        (
            "sent",
            lamport_tx(11, &[SOL_OWNER], (2_000_000_000, 999_995_000), None),
        ),
        ("failed", failed),
        // Funds the token account, which the wallet's own signatures do not list.
        (
            "tokens",
            lamport_tx(
                12,
                &[SOL_OTHER, SOL_USDC_ACCOUNT],
                (0, 0),
                Some((0, 25_000_000)),
            ),
        ),
        (
            "closed",
            lamport_tx(
                13,
                &[SOL_OWNER, SOL_USDC_ACCOUNT],
                (999_990_000, 999_985_000),
                Some((25_000_000, 0)),
            ),
        ),
    ];
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["closed", "failed", "sent", "received"]),
        (SOL_USDC_ACCOUNT, &["closed", "tokens"]),
    ];
    solana_chain(&h, 999_985_000, &listed, &txs).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY), ("USDC", "1", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;

    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (10, "Solana reçu : 2.00000000 SOL", "200"),
            (11, "Solana envoyé : 1.00000500 SOL", "-100"),
            (12, "Frais de réseau Solana : 0.00000500 SOL", "0"),
            (12, "Solana reçu : 25.00000000 USDC", "25"),
            (13, "Frais de réseau Solana : 0.00000500 SOL", "0"),
            (13, "Solana envoyé : 25.00000000 USDC", "-25"),
        ])
    );
    assert_eq!(history(&h, id).await.len(), 5);

    // A second sync reads no stored transaction again.
    solana_chain(&h, 999_985_000, &listed, &txs).await;
    resync(&h).await;
    h.settle().await;
    let requests = h.chain.received_requests().await.expect("recorded");
    let read = requests
        .iter()
        .filter(|r| String::from_utf8_lossy(&r.body).contains("\"getTransaction\""))
        .count();
    assert_eq!(read, 0);
    assert_eq!(rows(&h, id).await.len(), 6);
}

#[tokio::test]
async fn a_solana_wallet_imported_before_phantom_staked_sol_was_known_gains_it() {
    let h = Harness::new().await;
    let mut staked = lamport_tx(
        11,
        &[SOL_OWNER, SOL_USDC_ACCOUNT],
        (3_000_000_000, 1_000_000_000),
        Some((0, 1_500_000_000)),
    );
    for side in ["preTokenBalances", "postTokenBalances"] {
        staked["meta"][side][0]["mint"] = json!(PSOL_MINT);
        staked["meta"][side][0]["uiTokenAmount"]["decimals"] = json!(9);
    }
    let received = lamport_tx(10, &[SOL_OTHER, SOL_OWNER], (0, 3_000_000_000), None);
    // What an unknown mint amounts to: no token balance is read.
    let mut unknown = staked.clone();
    unknown["meta"]["preTokenBalances"] = json!([]);
    unknown["meta"]["postTokenBalances"] = json!([]);
    let before = [("received", received.clone()), ("staked", unknown)];
    let txs = [("received", received), ("staked", staked)];
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["staked", "received"]),
        (SOL_USDC_ACCOUNT, &["staked"]),
    ];
    let held = json!([{
        "pubkey": SOL_USDC_ACCOUNT,
        "account": {"data": {"parsed": {"info": {
            "mint": PSOL_MINT,
            "tokenAmount": {"amount": "1500000000", "decimals": 9, "uiAmountString": "1.5"}
        }}}}
    }]);
    solana_chain(&h, 1_000_000_000, &listed, &before).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY), ("PSOL", "120", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;
    assert_eq!(rows(&h, id).await.len(), 2);

    solana_chain_holding(&h, 1_000_000_000, held.clone(), &listed, &txs).await;
    resync(&h).await;
    h.settle().await;

    assert_eq!(
        h.holdings(id).await,
        vec![("PSOL".into(), d("1.5")), ("SOL".into(), d("1"))]
    );
    assert_eq!(h.snapshot(id).await, Some(d("280")));
    assert_eq!(rows(&h, id).await.len(), 3);

    // The stored PSOL row counts towards the balances: nothing is read again.
    solana_chain_holding(&h, 1_000_000_000, held, &listed, &txs).await;
    resync(&h).await;
    h.settle().await;
    let requests = h.chain.received_requests().await.expect("recorded");
    assert!(
        !requests
            .iter()
            .any(|r| String::from_utf8_lossy(&r.body).contains("\"getTransaction\""))
    );
    assert_eq!(rows(&h, id).await.len(), 3);
}

/// A transaction of a January day that moves the lamports of the wallet and of its stake account.
fn stake_tx(day: u32, keys: &[&str], sol: (i64, i64), stake: (i64, i64), info: Value) -> Value {
    let mut tx = lamport_tx(day, keys, sol, None);
    let at = keys.iter().position(|k| *k == SOL_STAKE).expect("stake");
    tx["meta"]["preBalances"][at] = json!(stake.0);
    tx["meta"]["postBalances"][at] = json!(stake.1);
    tx["transaction"]["message"]["instructions"] = json!([{
        "programId": "Stake11111111111111111111111111111111111111",
        "parsed": {"type": info["type"], "info": info["info"]}
    }]);
    tx
}

/// 5 SOL in on the 10th, 3 of them staked on the 11th. A tip reaches the stake account on the 13th.
fn staking_txs() -> Vec<(&'static str, Value)> {
    let initialize = json!({"type": "initialize", "info": {
        "stakeAccount": SOL_STAKE, "authorized": {"staker": SOL_OWNER, "withdrawer": SOL_OWNER}
    }});
    vec![
        (
            "received",
            lamport_tx(10, &[SOL_OTHER, SOL_OWNER], (0, 5_000_000_000), None),
        ),
        (
            "staked",
            stake_tx(
                11,
                &[SOL_OWNER, SOL_STAKE],
                (5_000_000_000, 1_999_995_000),
                (0, 3_000_000_000),
                initialize,
            ),
        ),
        (
            "tip",
            stake_tx(
                13,
                &[SOL_OTHER, SOL_STAKE, JITO_TIPS],
                (0, 0),
                (3_010_000_000, 3_011_000_000),
                json!({}),
            ),
        ),
    ]
}

/// One slot an epoch, so a day is an epoch: the 12th earned 0.01 SOL, paid on the 13th.
async fn staking_rewards(h: &Harness) {
    let answer = |wanted: Value, result: Value, priority: u8| {
        Mock::given(method("POST"))
            .and(path("/solana"))
            .and(body_partial_json(wanted))
            .respond_with(rpc_result(result))
            .with_priority(priority)
    };
    let epoch = json!({"epoch": 15, "slotsInEpoch": 1});
    let paid = json!([{"epoch": 12, "effectiveSlot": 13, "amount": 10_000_000}]);
    let asked = json!({
        "method": "getInflationReward", "params": [[SOL_STAKE], {"epoch": 12}]
    });
    for mock in [
        answer(json!({"method": "getEpochInfo"}), epoch, 5),
        answer(asked, paid, 4),
        answer(json!({"method": "getInflationReward"}), json!([null]), 5),
        answer(
            json!({"method": "getBlockTime", "params": [13]}),
            json!(noon(13)),
            5,
        ),
    ] {
        mock.mount(&h.chain).await;
    }
}

/// A node that knows of no reward, whatever [`staking_rewards`] says.
async fn no_reward(h: &Harness) {
    Mock::given(method("POST"))
        .and(path("/solana"))
        .and(body_partial_json(json!({"method": "getInflationReward"})))
        .respond_with(|request: &wiremock::Request| {
            let asked: Value = serde_json::from_slice(&request.body).expect("json");
            let accounts = asked["params"][0].as_array().map_or(0, Vec::len);
            rpc_result(json!(vec![Value::Null; accounts]))
        })
        .with_priority(1)
        .mount(&h.chain)
        .await;
}

async fn asked(h: &Harness, method: &str) -> usize {
    let requests = h.chain.received_requests().await.expect("recorded");
    let wanted = format!("\"{method}\"");
    requests
        .iter()
        .filter(|r| String::from_utf8_lossy(&r.body).contains(&wanted))
        .count()
}

#[tokio::test]
async fn staked_sol_stays_in_the_wallet_and_its_rewards_are_dated_rows() {
    let h = Harness::new().await;
    let txs = staking_txs();
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["staked", "received"]),
        (SOL_STAKE, &["tip", "staked"]),
    ];
    solana_chain(&h, 1_999_995_000, &listed, &txs).await;
    solana_stakes(&h, SOL_OWNER, &[3_011_000_000]).await;
    staking_rewards(&h).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;

    let all = expected(&[
        (10, "Solana reçu : 5.00000000 SOL", "500"),
        (11, "Frais de réseau Solana : 0.00000500 SOL", "0"),
        (13, "Récompense de staking Solana : 0.00100000 SOL", "0.10"),
        (13, "Récompense de staking Solana : 0.01000000 SOL", "1"),
    ]);
    assert_eq!(descriptions(rows(&h, id).await), all);
    assert_eq!(
        kinds(&h, id).await,
        [("ONCHAIN_IN", 1), ("ONCHAIN_OUT", 1), ("STAKING_REWARD", 2)]
            .map(|(kind, n)| (Some(kind.to_owned()), n))
    );
    assert_eq!(
        balances(&h, id).await,
        vec![
            (jan(10), d("500")),
            (jan(11), d("500")),
            (jan(12), d("500")),
            (jan(13), d("501.10")),
            (jan(14), d("501.10")),
        ]
    );

    // A second sync asks for the epochs since the last reward, and reads nothing else again.
    solana_chain(&h, 1_999_995_000, &listed, &txs).await;
    solana_stakes(&h, SOL_OWNER, &[3_011_000_000]).await;
    staking_rewards(&h).await;
    resync(&h).await;
    h.settle().await;
    assert_eq!(asked(&h, "getTransaction").await, 0);
    assert_eq!(asked(&h, "getInflationReward").await, 3);
    assert_eq!(descriptions(rows(&h, id).await), all);
}

#[tokio::test]
async fn an_account_split_and_merged_by_a_third_party_staker_makes_no_row() {
    let h = Harness::new().await;
    const CHILD: &str = "Sp1itAccount1111111111111111111111111111";
    let mut txs = staking_txs();
    txs.pop();
    let staker = |day, kind: &str, info: Value, parent, child: (i64, i64)| {
        let info = json!({"type": kind, "info": info});
        let mut tx = stake_tx(day, &[SOL_OTHER, SOL_STAKE, CHILD], (0, 0), parent, info);
        tx["meta"]["preBalances"][2] = json!(child.0);
        tx["meta"]["postBalances"][2] = json!(child.1);
        tx
    };
    let split = json!({
        "stakeAccount": SOL_STAKE, "newSplitAccount": CHILD, "stakeAuthority": SOL_OTHER
    });
    let merge = json!({
        "source": CHILD, "destination": SOL_STAKE, "stakeAuthority": SOL_OTHER
    });
    let (whole, part, rest) = (3_000_000_000, 2_000_000_000, 1_000_000_000);
    txs.push((
        "split",
        staker(12, "split", split, (whole, rest), (0, part)),
    ));
    txs.push((
        "merged",
        staker(13, "merge", merge, (rest, whole), (part, 0)),
    ));
    let listed: [(&str, &[&str]); 3] = [
        (SOL_OWNER, &["staked", "received"]),
        (SOL_STAKE, &["merged", "split", "staked"]),
        (CHILD, &["merged", "split"]),
    ];
    solana_chain(&h, 1_999_995_000, &listed, &txs).await;
    solana_stakes(&h, SOL_OWNER, &[whole]).await;
    no_reward(&h).await;
    staking_rewards(&h).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;

    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (10, "Solana reçu : 5.00000000 SOL", "500"),
            (11, "Frais de réseau Solana : 0.00000500 SOL", "0"),
        ])
    );
}

#[tokio::test]
async fn a_stake_account_handed_over_counts_from_that_day() {
    let h = Harness::new().await;
    let held = 4_000_000_000;
    let initialize = json!({"type": "initialize", "info": {
        "stakeAccount": SOL_STAKE, "authorized": {"staker": SOL_OTHER, "withdrawer": SOL_OTHER}
    }});
    let authorize = json!({"type": "authorize", "info": {
        "stakeAccount": SOL_STAKE, "authorityType": "Withdrawer",
        "authority": SOL_OTHER, "newAuthority": SOL_OWNER
    }});
    let mut failed = stake_tx(
        14,
        &[SOL_OTHER, SOL_STAKE, SOL_OWNER],
        (0, 0),
        (4_010_000_000, 4_010_000_000),
        authorize.clone(),
    );
    failed["meta"]["err"] = json!({"InstructionError": [0, "Custom"]});
    let txs = [
        ("failed", failed),
        (
            "opened",
            stake_tx(10, &[SOL_OTHER, SOL_STAKE], (0, 0), (0, held), initialize),
        ),
        (
            "given",
            stake_tx(
                12,
                &[SOL_OTHER, SOL_STAKE, SOL_OWNER],
                (0, 0),
                (held, held),
                authorize,
            ),
        ),
    ];
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["failed", "given"]),
        (SOL_STAKE, &["failed", "given", "opened"]),
    ];
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);
    let all = expected(&[
        (12, "Solana reçu : 4.00000000 SOL", "400"),
        (13, "Récompense de staking Solana : 0.01000000 SOL", "1"),
    ]);
    let mut account = None;
    for _ in 0..2 {
        solana_chain(&h, 0, &listed, &txs).await;
        solana_stakes(&h, SOL_OWNER, &[4_010_000_000]).await;
        staking_rewards(&h).await;
        let id = match account {
            Some(id) => {
                resync(&h).await;
                h.settle().await;
                id
            }
            None => add_settled(&h, "SOLANA", SOL_OWNER).await,
        };
        account = Some(id);
        assert_eq!(descriptions(rows(&h, id).await), all);
    }
}

#[tokio::test]
async fn a_dust_row_stored_as_zero_survives_the_next_sync() {
    let h = Harness::new().await;
    let txs = [
        (
            "received",
            lamport_tx(10, &[SOL_OTHER, SOL_OWNER], (0, 2_000_000_000), None),
        ),
        (
            "dust",
            lamport_tx(
                11,
                &[SOL_OTHER, SOL_OWNER],
                (2_000_000_000, 2_000_000_003),
                None,
            ),
        ),
    ];
    let listed: [(&str, &[&str]); 1] = [(SOL_OWNER, &["dust", "received"])];
    solana_chain(&h, 2_000_000_003, &listed, &txs).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);
    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;
    assert_eq!(rows(&h, id).await.len(), 2);

    resync(&h).await;
    h.settle().await;

    assert_eq!(rows(&h, id).await.len(), 2);
}

#[tokio::test]
async fn rewards_that_cannot_be_read_write_nothing() {
    let h = Harness::new().await;
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["staked", "received"]),
        (SOL_STAKE, &["tip", "staked"]),
    ];
    solana_chain(&h, 1_999_995_000, &listed, &staking_txs()).await;
    solana_stakes(&h, SOL_OWNER, &[3_011_000_000]).await;
    // The stake account then holds more than its transactions say.
    no_reward(&h).await;
    staking_rewards(&h).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;

    assert!(rows(&h, id).await.is_empty());
    assert!(history(&h, id).await.is_empty());
    assert_eq!(h.snapshot(id).await, Some(d("501.10")));
}

#[tokio::test]
async fn rows_that_showed_a_past_stake_as_sent_are_corrected() {
    let h = Harness::new().await;
    let mut txs = staking_txs();
    let withdraw = json!({"type": "withdraw", "info": {
        "stakeAccount": SOL_STAKE, "destination": SOL_OWNER, "withdrawAuthority": SOL_OWNER
    }});
    txs.push((
        "withdrawn",
        stake_tx(
            14,
            &[SOL_OWNER, SOL_STAKE],
            (1_999_995_000, 5_010_990_000),
            (3_011_000_000, 0),
            withdraw,
        ),
    ));
    let listed: [(&str, &[&str]); 2] = [
        (SOL_OWNER, &["withdrawn", "staked", "received"]),
        (SOL_STAKE, &["withdrawn", "tip", "staked"]),
    ];
    // As it was read before: no stake account is recognised.
    let mut unread = txs.clone();
    for (_, tx) in &mut unread {
        tx["transaction"]["message"]["instructions"] = json!([]);
    }
    solana_chain(&h, 5_010_990_000, &listed, &unread).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);
    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;
    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (10, "Solana reçu : 5.00000000 SOL", "500"),
            (11, "Solana envoyé : 3.00000500 SOL", "-300"),
            (14, "Solana reçu : 3.01099500 SOL", "301.10"),
        ])
    );
    // What the migration does to the rows of a Solana wallet.
    picsou::db::query("UPDATE \"transaction\" SET type = NULL WHERE account_id = $1")
        .bind(id)
        .execute(&h.app.state.db)
        .await
        .expect("untyped");

    solana_chain(&h, 5_010_990_000, &listed, &txs).await;
    staking_rewards(&h).await;
    resync(&h).await;
    h.settle().await;

    assert_eq!(
        descriptions(rows(&h, id).await),
        expected(&[
            (10, "Solana reçu : 5.00000000 SOL", "500"),
            (11, "Frais de réseau Solana : 0.00000500 SOL", "0"),
            (13, "Récompense de staking Solana : 0.00100000 SOL", "0.10"),
            (13, "Récompense de staking Solana : 0.01000000 SOL", "1"),
            (14, "Frais de réseau Solana : 0.00000500 SOL", "0"),
        ])
    );
    assert!(kinds(&h, id).await.iter().all(|(kind, _)| kind.is_some()));
    assert_eq!(balances(&h, id).await[1], (jan(11), d("500")));
}

#[tokio::test]
async fn solana_transactions_that_do_not_add_up_write_nothing() {
    let h = Harness::new().await;
    let txs = [(
        "received",
        lamport_tx(10, &[SOL_OWNER], (0, 2_000_000_000), None),
    )];
    solana_chain(&h, 3_000_000_000, &[(SOL_OWNER, &["received"])], &txs).await;
    h.steady_prices(&[("SOL", "100", EVERY_DAY)]);

    let id = add_settled(&h, "SOLANA", SOL_OWNER).await;

    assert!(rows(&h, id).await.is_empty());
    assert!(history(&h, id).await.is_empty());
    assert_eq!(h.snapshot(id).await, Some(d("300")));
}
