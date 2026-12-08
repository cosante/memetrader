//! Reconstructs a real executed fill price, in SOL per token, from one
//! real transaction's own balance deltas — read over **public Solana
//! RPC** (`getTransaction`, read-only, no key) for the wallet's own
//! real on-chain history. This is venue-agnostic by construction: it
//! never decodes a pump.fun/PumpSwap/Raydium instruction at all, only
//! how the trading wallet's own SOL and token balances changed across
//! the transaction — the same signature `~/.padre-bot/bot.log` already
//! logs on every real `BUY`/`AUTO-BUY`/`SELL` line.
//!
//! Combined with [`crate::price_source::DexScreenerClient::
//! snapshot_now`]'s `price_native_sol` (the mint's *current* price,
//! also in SOL), [`crate::real_path::build_real_price_path`] can
//! compare "now" to "entry" as a pure SOL/SOL ratio — never needing an
//! absolute, possibly-stale historical USD/SOL exchange rate at all.
//!
//! **Named limitation**: the wallet's SOL balance delta includes the
//! network fee it paid as the transaction's signer/payer (a few
//! thousand lamports, typically <0.00005 SOL) — this slightly
//! overstates SOL spent on a buy and understates SOL received on a
//! sell. At this workspace's real trade sizes (0.025-0.05 SOL per
//! trade, `plans/memetrader.md`'s own numbers), that is a <0.2% bias,
//! named here rather than corrected away, since correcting it would
//! require re-deriving which instruction in the transaction was the
//! actual fee versus a tip/bribe — out of scope for a price
//! reconstruction.

use serde::Deserialize;

use crate::error::{ExitPolicyError, ExitPolicyResult};

/// A thin, read-only public Solana JSON-RPC client for the one method
/// this module needs: `getTransaction`. Deliberately not `rpc::Pool`
/// (that crate's full `Pool`/failover machinery is `pub(crate)` beyond
/// `AccountFetcher`, same reasoning `shadow::sources::PumpfunOnchain`
/// already documents for its own minimal client).
pub struct SolanaOnchainClient {
    client: reqwest::Client,
    rpc_http_url: String,
}

/// One real transaction's real fill: `price_sol_per_token` is already
/// the reconstructed price, kept alongside the two raw deltas it was
/// divided from so a report can show its work.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillPrice {
    pub price_sol_per_token: f64,
    pub sol_delta_abs: f64,
    pub token_delta_abs: f64,
}

#[derive(Debug, Deserialize)]
struct GetTransactionEnvelope {
    result: Option<GetTransactionResult>,
    error: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct GetTransactionResult {
    transaction: TxTransaction,
    meta: TxMeta,
}

#[derive(Debug, Deserialize)]
struct TxTransaction {
    message: TxMessage,
}

#[derive(Debug, Deserialize)]
struct TxMessage {
    #[serde(rename = "accountKeys")]
    account_keys: Vec<AccountKeyEntry>,
}

/// `jsonParsed` encoding returns an object per key; some older/local
/// fixtures in this crate's own tests use the plain-string shape too —
/// both are accepted so a test does not have to fabricate every other
/// `jsonParsed` field just to exercise this one.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AccountKeyEntry {
    Parsed { pubkey: String },
    Plain(String),
}

impl AccountKeyEntry {
    fn pubkey(&self) -> &str {
        match self {
            AccountKeyEntry::Parsed { pubkey } => pubkey,
            AccountKeyEntry::Plain(s) => s,
        }
    }
}

#[derive(Debug, Deserialize)]
struct TxMeta {
    #[serde(rename = "preBalances")]
    pre_balances: Vec<u64>,
    #[serde(rename = "postBalances")]
    post_balances: Vec<u64>,
    #[serde(rename = "preTokenBalances", default)]
    pre_token_balances: Vec<TokenBalanceEntry>,
    #[serde(rename = "postTokenBalances", default)]
    post_token_balances: Vec<TokenBalanceEntry>,
}

#[derive(Debug, Deserialize)]
struct TokenBalanceEntry {
    mint: String,
    owner: Option<String>,
    #[serde(rename = "uiTokenAmount")]
    ui_token_amount: UiTokenAmount,
}

#[derive(Debug, Deserialize)]
struct UiTokenAmount {
    #[serde(rename = "uiAmount")]
    ui_amount: Option<f64>,
}

fn owned_ui_amount(entries: &[TokenBalanceEntry], owner: &str, mint: &str) -> f64 {
    entries
        .iter()
        .find(|e| e.owner.as_deref() == Some(owner) && e.mint == mint)
        .and_then(|e| e.ui_token_amount.ui_amount)
        .unwrap_or(0.0)
}

impl SolanaOnchainClient {
    pub fn new(rpc_http_url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            rpc_http_url: rpc_http_url.into(),
        }
    }

    /// `getTransaction`, retrying a public-RPC rate limit
    /// (`{"code":429,...}` inside the JSON-RPC envelope, not an HTTP
    /// status — confirmed live against `api.mainnet-beta.solana.com`
    /// 2026-12-06, which answers 429s with `200 OK` and an `error`
    /// object) up to 3 times with exponential backoff, since a free
    /// public endpoint rate-limiting a handful of real calls is an
    /// operational hiccup, not grounds to fabricate or skip a real
    /// trade's data.
    async fn fetch_transaction_with_retry(
        &self,
        signature: &str,
    ) -> ExitPolicyResult<Option<GetTransactionResult>> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getTransaction",
            "params": [signature, {"encoding": "jsonParsed", "maxSupportedTransactionVersion": 0}],
        });
        let max_attempts = 6u32;
        for attempt in 0..max_attempts {
            let resp = self
                .client
                .post(&self.rpc_http_url)
                .json(&body)
                .send()
                .await
                .map_err(|e| ExitPolicyError::Source(format!("getTransaction {signature}: {e}")))?;
            let parsed: GetTransactionEnvelope = resp.json().await.map_err(|e| {
                ExitPolicyError::Source(format!("getTransaction {signature}: bad json: {e}"))
            })?;
            if let Some(err) = &parsed.error {
                let is_rate_limited = err.get("code").and_then(|c| c.as_i64()) == Some(429);
                if is_rate_limited && attempt + 1 < max_attempts {
                    let backoff_ms = 1_500u64 * 2u64.pow(attempt);
                    tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                    continue;
                }
                return Err(ExitPolicyError::Source(format!(
                    "getTransaction {signature}: rpc error {err}"
                )));
            }
            return Ok(parsed.result);
        }
        unreachable!("loop always returns Ok/Err before exhausting max_attempts")
    }

    /// Reconstructs `wallet`'s real fill price for `mint` from the
    /// real transaction `signature` — `sol_delta / token_delta` of
    /// `wallet`'s own balances, before vs. after. `Ok(None)` when the
    /// transaction cannot be found, or when `wallet` had no token
    /// balance change for `mint` in it at all (should not happen for a
    /// real buy/sell signature, but never assumed) — the caller treats
    /// this as "no real fill price for this leg", never a fabricated
    /// one.
    pub async fn wallet_fill_price(
        &self,
        signature: &str,
        wallet: &str,
        mint: &str,
    ) -> ExitPolicyResult<Option<FillPrice>> {
        let Some(result) = self.fetch_transaction_with_retry(signature).await? else {
            return Ok(None);
        };

        let wallet_idx = result
            .transaction
            .message
            .account_keys
            .iter()
            .position(|k| k.pubkey() == wallet);
        let Some(wallet_idx) = wallet_idx else {
            return Ok(None);
        };

        let pre_lamports = *result.meta.pre_balances.get(wallet_idx).unwrap_or(&0);
        let post_lamports = *result.meta.post_balances.get(wallet_idx).unwrap_or(&0);
        let sol_delta = (post_lamports as f64 - pre_lamports as f64) / 1_000_000_000.0;

        let pre_tokens = owned_ui_amount(&result.meta.pre_token_balances, wallet, mint);
        let post_tokens = owned_ui_amount(&result.meta.post_token_balances, wallet, mint);
        let token_delta = post_tokens - pre_tokens;

        if token_delta == 0.0 {
            return Ok(None);
        }

        Ok(Some(FillPrice {
            price_sol_per_token: sol_delta.abs() / token_delta.abs(),
            sol_delta_abs: sol_delta.abs(),
            token_delta_abs: token_delta.abs(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn fixture_tx(
        wallet: &str,
        mint: &str,
        pre_sol: u64,
        post_sol: u64,
        pre_tok: f64,
        post_tok: f64,
    ) -> serde_json::Value {
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "transaction": {
                    "message": {
                        "accountKeys": [
                            {"pubkey": wallet},
                            {"pubkey": "SomeOtherAccount11111111111111111111111111"},
                        ]
                    }
                },
                "meta": {
                    "preBalances": [pre_sol, 0],
                    "postBalances": [post_sol, 0],
                    "preTokenBalances": [
                        {"mint": mint, "owner": wallet, "uiTokenAmount": {"uiAmount": pre_tok}}
                    ],
                    "postTokenBalances": [
                        {"mint": mint, "owner": wallet, "uiTokenAmount": {"uiAmount": post_tok}}
                    ],
                }
            }
        })
    }

    #[tokio::test]
    async fn reconstructs_a_real_buy_fill_price_from_balance_deltas() {
        let server = MockServer::start().await;
        let wallet = "Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH";
        let mint = "MintX";
        // Spent 0.05 SOL, received 1,000,000 tokens -> price 0.00000005 SOL/token.
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(fixture_tx(
                wallet,
                mint,
                1_000_000_000,
                950_000_000,
                0.0,
                1_000_000.0,
            )))
            .mount(&server)
            .await;

        let client = SolanaOnchainClient::new(server.uri());
        let fill = client
            .wallet_fill_price("sig1", wallet, mint)
            .await
            .unwrap()
            .unwrap();
        assert!((fill.price_sol_per_token - 0.00000005).abs() < 1e-12);
        assert_eq!(fill.sol_delta_abs, 0.05);
        assert_eq!(fill.token_delta_abs, 1_000_000.0);
    }

    #[tokio::test]
    async fn returns_none_when_the_wallet_had_no_token_balance_change() {
        let server = MockServer::start().await;
        let wallet = "Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH";
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(fixture_tx(
                wallet,
                "MintX",
                1_000_000_000,
                999_995_000,
                5.0,
                5.0,
            )))
            .mount(&server)
            .await;

        let client = SolanaOnchainClient::new(server.uri());
        assert!(client
            .wallet_fill_price("sig1", wallet, "MintX")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn returns_none_when_the_transaction_cannot_be_found() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": null
            })))
            .mount(&server)
            .await;

        let client = SolanaOnchainClient::new(server.uri());
        assert!(client
            .wallet_fill_price("missing-sig", "Wallet", "MintX")
            .await
            .unwrap()
            .is_none());
    }
}
