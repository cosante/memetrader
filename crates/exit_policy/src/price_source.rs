//! The one real, keyless, public price source this module reads:
//! **DexScreener**'s current pair snapshot for a mint — both its USD
//! price and its *native* (SOL) price, the same instant, from the same
//! pair. **Never CoinGecko/GeckoTerminal** — same rule
//! `crates/shadow/src/sources.rs` and `data/signal/fetch-outcomes.mjs`
//! already follow.
//!
//! Real on-chain history (the mint's price *at entry*, reconstructed
//! from the buy transaction's own balance deltas) is
//! [`crate::onchain`]'s job, over public Solana RPC — see that
//! module's doc comment for why the two together let
//! [`crate::real_path::build_real_price_path`] compare "now" to "entry"
//! without ever touching an absolute, possibly-stale USD/SOL exchange
//! rate: both ends of that ratio are expressed in SOL.

use serde::Deserialize;

use crate::error::{ExitPolicyError, ExitPolicyResult};

/// `https://api.dexscreener.com` — the exact host
/// `crates/shadow/src/sources.rs::DexScreenerClient` already polls for
/// discovery/price; this is a separate, minimal client for the two
/// additional fields that module does not read (native/SOL price, and
/// a price for a mint that may no longer be freshly "discoverable").
pub struct DexScreenerClient {
    client: reqwest::Client,
    base_url: String,
}

/// One mint's current snapshot, picked from whichever returned pair
/// has the most USD liquidity (same "pick the primary market"
/// convention `shadow`'s client uses).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DexSnapshot {
    pub price_usd: f64,
    /// Price denominated in the pair's quote token — SOL, for every
    /// pump.fun/PumpSwap/Raydium-SOL pair this workspace ever trades.
    pub price_native_sol: f64,
    pub liquidity_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct DexPairsResponse {
    pairs: Option<Vec<DexPair>>,
}

#[derive(Debug, Deserialize)]
struct DexPair {
    #[serde(rename = "priceUsd")]
    price_usd: Option<String>,
    #[serde(rename = "priceNative")]
    price_native: Option<String>,
    liquidity: Option<DexLiquidity>,
}

#[derive(Debug, Deserialize)]
struct DexLiquidity {
    usd: Option<f64>,
}

impl DexScreenerClient {
    pub fn new() -> Self {
        Self::with_base_url("https://api.dexscreener.com")
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    /// `Ok(None)` means DexScreener has no pair at all for this mint
    /// right now (fully dead liquidity, or a token new enough not to
    /// be indexed yet) — never an error on its own; a caller building
    /// a price path treats this as "no 'now' point available", named
    /// honestly, never a fabricated price.
    pub async fn snapshot_now(&self, mint: &str) -> ExitPolicyResult<Option<DexSnapshot>> {
        let url = format!("{}/latest/dex/tokens/{}", self.base_url, mint);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| ExitPolicyError::Source(format!("dexscreener price {mint}: {e}")))?;
        if !resp.status().is_success() {
            return Err(ExitPolicyError::Source(format!(
                "dexscreener price {mint}: non-success status {}",
                resp.status()
            )));
        }
        let parsed: DexPairsResponse = resp.json().await.map_err(|e| {
            ExitPolicyError::Source(format!("dexscreener price {mint}: bad json: {e}"))
        })?;
        let best = parsed.pairs.unwrap_or_default().into_iter().max_by(|a, b| {
            let la = a.liquidity.as_ref().and_then(|l| l.usd).unwrap_or(0.0);
            let lb = b.liquidity.as_ref().and_then(|l| l.usd).unwrap_or(0.0);
            la.total_cmp(&lb)
        });
        let Some(pair) = best else {
            return Ok(None);
        };
        let (Some(price_usd), Some(price_native_sol)) = (
            pair.price_usd
                .as_deref()
                .and_then(|s| s.parse::<f64>().ok()),
            pair.price_native
                .as_deref()
                .and_then(|s| s.parse::<f64>().ok()),
        ) else {
            return Ok(None);
        };
        Ok(Some(DexSnapshot {
            price_usd,
            price_native_sol,
            liquidity_usd: pair.liquidity.and_then(|l| l.usd),
        }))
    }
}

impl Default for DexScreenerClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn snapshot_now_picks_the_highest_liquidity_pair_and_reads_both_prices() {
        let server = MockServer::start().await;
        Mock::given(path("/latest/dex/tokens/MintA"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "pairs": [
                    {"priceUsd": "0.01", "priceNative": "0.00005", "liquidity": {"usd": 500.0}},
                    {"priceUsd": "0.02", "priceNative": "0.0001", "liquidity": {"usd": 50000.0}},
                ]
            })))
            .mount(&server)
            .await;

        let client = DexScreenerClient::with_base_url(server.uri());
        let snap = client.snapshot_now("MintA").await.unwrap().unwrap();
        assert_eq!(snap.price_usd, 0.02);
        assert_eq!(snap.price_native_sol, 0.0001);
        assert_eq!(snap.liquidity_usd, Some(50000.0));
    }

    #[tokio::test]
    async fn snapshot_now_is_none_with_no_pairs() {
        let server = MockServer::start().await;
        Mock::given(path("/latest/dex/tokens/MintB"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"pairs": []})),
            )
            .mount(&server)
            .await;

        let client = DexScreenerClient::with_base_url(server.uri());
        assert!(client.snapshot_now("MintB").await.unwrap().is_none());
    }
}
