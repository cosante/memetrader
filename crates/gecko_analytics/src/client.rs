//! Thin, real HTTP client over CoinGecko's public API.
//!
//! **Verified live, 2026-12-06**: the Onchain DEX endpoints (`/onchain/
//! ...`, e.g. `trending_pools`) return `401 Requests without API key
//! are not allowed for this endpoint` with no key at all — despite
//! CoinGecko's own "Keyless Public API" docs listing 20 onchain
//! endpoints as keyless, a real, repeated, UA-varied check against the
//! live API on this date found every onchain call 401s without a key.
//! `/coins/markets` (plain market data, no onchain pool fields) is
//! genuinely keyless and returns 200 with no key, verified the same
//! way. This client is honest about that gap: [`Self::trending_pools`]
//! only runs if `COINGECKO_API_KEY` is set and fails loudly otherwise
//! ([`GeckoError::MissingApiKey`]), and the binary falls back to
//! [`Self::coin_markets`] automatically — see `src/bin/
//! longtail_analytics.rs`.
//!
//! `COINGECKO_API_KEY` (the free Demo/Analyst plan key every Long Tail
//! hackathon builder can claim at zero cost, 100 calls/min / 10,000
//! calls/month — see README.md) is sent as `x-cg-demo-api-key`, the
//! header CoinGecko's own docs name for this plan on `api.coingecko.com`
//! (not `x-cg-pro-api-key`, which is for the paid Pro plan on a
//! different base URL).

use serde_json::Value;

use crate::error::{GeckoError, GeckoResult};

pub const COINGECKO_API_KEY_ENV: &str = "COINGECKO_API_KEY";
const BASE_URL: &str = "https://api.coingecko.com/api/v3";

pub struct GeckoClient {
    http: reqwest::Client,
    api_key: Option<String>,
}

impl GeckoClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            // CoinGecko's public tier 403s a request with no User-Agent
            // at all (confirmed live, 2026-12-06) — a real, descriptive
            // one, not a browser-spoof, per CoinGecko's own error text.
            .user_agent("memetrader-gecko-analytics/0.1 (Superteam Earn Long Tail hackathon, Analytics track)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            api_key: std::env::var(COINGECKO_API_KEY_ENV).ok(),
        }
    }

    pub fn has_api_key(&self) -> bool {
        self.api_key.is_some()
    }

    /// `GET /onchain/networks/{network}/trending_pools?page={page}` —
    /// real, live CoinGecko Onchain DEX pool data (liquidity, volume,
    /// buyer/sellers, price-change windows). Requires
    /// `COINGECKO_API_KEY`; returns [`GeckoError::MissingApiKey`]
    /// immediately, with no network call, if it is not set — see this
    /// module's own doc comment for why this endpoint is not actually
    /// keyless despite CoinGecko's "Keyless Public API" docs.
    pub async fn trending_pools(&self, network: &str, page: u32) -> GeckoResult<Value> {
        let endpoint = format!("onchain/networks/{network}/trending_pools");
        if self.api_key.is_none() {
            return Err(GeckoError::MissingApiKey {
                endpoint,
                env_var: COINGECKO_API_KEY_ENV,
            });
        }
        let url = format!("{BASE_URL}/{endpoint}?page={page}");
        self.get_json(&endpoint, &url).await
    }

    /// `GET /coins/markets?vs_currency=usd&category={category}&order={order}`
    /// — real, live, genuinely keyless CoinGecko market data (price,
    /// market cap, 24h volume/high/low, ATH/ATL). `order=market_cap_asc`
    /// surfaces the smallest-cap coins in the category first — the
    /// actual "long tail" of the market, by market cap, not just by
    /// name. Works with no `COINGECKO_API_KEY` at all; sent if set.
    pub async fn coin_markets(
        &self,
        category: &str,
        order: &str,
        per_page: u32,
    ) -> GeckoResult<Value> {
        let endpoint = "coins/markets".to_string();
        let url = format!(
            "{BASE_URL}/coins/markets?vs_currency=usd&category={category}&order={order}&per_page={per_page}"
        );
        self.get_json(&endpoint, &url).await
    }

    async fn get_json(&self, endpoint: &str, url: &str) -> GeckoResult<Value> {
        let mut request = self.http.get(url);
        if let Some(key) = &self.api_key {
            request = request.header("x-cg-demo-api-key", key);
        }

        let response = request.send().await.map_err(|e| GeckoError::Http {
            endpoint: endpoint.to_string(),
            detail: e.to_string(),
        })?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(GeckoError::BadStatus {
                endpoint: endpoint.to_string(),
                status: status.as_u16(),
                body,
            });
        }

        let body = response.text().await.map_err(|e| GeckoError::Http {
            endpoint: endpoint.to_string(),
            detail: e.to_string(),
        })?;

        serde_json::from_str(&body).map_err(|e| GeckoError::Parse(endpoint.to_string(), e))
    }
}

impl Default for GeckoClient {
    fn default() -> Self {
        Self::new()
    }
}
