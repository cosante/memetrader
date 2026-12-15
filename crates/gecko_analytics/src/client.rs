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

use serde::{Deserialize, Serialize};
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

    /// `GET /coins/{platform}/contract/{contract_address}` — real,
    /// live, genuinely keyless CoinGecko lookup of a coin by its
    /// on-chain contract/mint address rather than by CoinGecko's own
    /// human-chosen coin id (which a caller holding only a Solana mint
    /// address never has). `platform` is CoinGecko's own asset-platform
    /// id, e.g. `"solana"`. Returns the coin's live USD price plotted
    /// against its own all-time-high USD price — the "price vs ATH"
    /// read this method exists for; see
    /// `risk::ath_gate` (the `risk` crate, this workspace's live
    /// trading-decision path) for the one real caller that turns this
    /// into a gate a strategy can act on.
    pub async fn contract_price_vs_ath(
        &self,
        platform: &str,
        contract_address: &str,
    ) -> GeckoResult<ContractPriceVsAth> {
        let endpoint = format!("coins/{platform}/contract/{contract_address}");
        let url = format!(
            "{BASE_URL}/coins/{platform}/contract/{contract_address}\
             ?localization=false&tickers=false&market_data=true\
             &community_data=false&developer_data=false"
        );
        let body = self.get_json(&endpoint, &url).await?;
        ContractPriceVsAth::from_json(&endpoint, &body)
    }

    /// The same client with a caller-specific User-Agent (CoinGecko asks
    /// for a real, descriptive one; `parabolic_mcp` names itself).
    pub fn with_user_agent(user_agent: &str) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            api_key: std::env::var(COINGECKO_API_KEY_ENV).ok(),
        }
    }

    /// `GET /onchain/networks/{network}/tokens/{address}` — one token's
    /// live price, FDV, market cap, 24h volume and total liquidity across
    /// every pool CoinGecko indexes for it. Needs `COINGECKO_API_KEY`
    /// (verified live 2026-12-15: 200 with the Demo key).
    pub async fn onchain_token(&self, network: &str, address: &str) -> GeckoResult<Value> {
        let endpoint = format!("onchain/networks/{network}/tokens/{address}");
        self.require_key(&endpoint)?;
        let url = format!("{BASE_URL}/{endpoint}");
        self.get_json(&endpoint, &url).await
    }

    /// `GET /onchain/networks/{network}/tokens/{address}/pools` — the
    /// token's pools, deepest first, each with DEX, reserve, volume,
    /// price-change windows and buyer/seller counts. Needs the key.
    pub async fn onchain_token_pools(&self, network: &str, address: &str) -> GeckoResult<Value> {
        let endpoint = format!("onchain/networks/{network}/tokens/{address}/pools");
        self.require_key(&endpoint)?;
        let url = format!("{BASE_URL}/{endpoint}?page=1");
        self.get_json(&endpoint, &url).await
    }

    /// `GET /coins/{platform}/contract/{address}` as raw JSON: the keyless
    /// fallback when no key is set (listed coins only, no pool data).
    pub async fn contract_raw(&self, platform: &str, address: &str) -> GeckoResult<Value> {
        let endpoint = format!("coins/{platform}/contract/{address}");
        let url = format!(
            "{BASE_URL}/{endpoint}?localization=false&tickers=false&market_data=true\
             &community_data=false&developer_data=false"
        );
        self.get_json(&endpoint, &url).await
    }

    fn require_key(&self, endpoint: &str) -> GeckoResult<()> {
        if self.api_key.is_none() {
            return Err(GeckoError::MissingApiKey {
                endpoint: endpoint.to_string(),
                env_var: COINGECKO_API_KEY_ENV,
            });
        }
        Ok(())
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

/// One coin's live USD price plotted against its own all-time-high USD
/// price, looked up by on-chain contract/mint address via
/// [`GeckoClient::contract_price_vs_ath`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ContractPriceVsAth {
    pub current_price_usd: f64,
    pub ath_usd: f64,
    /// `current_price_usd / ath_usd * 100`, clamped to `0.0..=100.0`.
    /// Computed from the two raw USD figures rather than trusting
    /// CoinGecko's own `ath_change_percentage` field, which is signed
    /// (negative = down from ATH) and reads confusingly for this
    /// gate's purpose — this field is always a plain "how close to the
    /// all-time high is the live price, as a percentage" number.
    pub pct_of_ath: f64,
}

impl ContractPriceVsAth {
    fn from_json(endpoint: &str, body: &Value) -> GeckoResult<Self> {
        let current_price_usd = body
            .pointer("/market_data/current_price/usd")
            .and_then(Value::as_f64)
            .ok_or_else(|| GeckoError::MissingField {
                endpoint: endpoint.to_string(),
                field: "market_data.current_price.usd".to_string(),
            })?;
        let ath_usd = body
            .pointer("/market_data/ath/usd")
            .and_then(Value::as_f64)
            .ok_or_else(|| GeckoError::MissingField {
                endpoint: endpoint.to_string(),
                field: "market_data.ath.usd".to_string(),
            })?;
        let pct_of_ath = if ath_usd > 0.0 {
            (current_price_usd / ath_usd * 100.0).clamp(0.0, 100.0)
        } else {
            // An ATH of exactly zero is not a real price history —
            // never divide by it, and never report a false 0%/100%.
            return Err(GeckoError::MissingField {
                endpoint: endpoint.to_string(),
                field: "market_data.ath.usd (was zero or missing)".to_string(),
            });
        };
        Ok(Self {
            current_price_usd,
            ath_usd,
            pct_of_ath,
        })
    }
}

#[cfg(test)]
mod contract_price_vs_ath_tests {
    use super::*;

    #[test]
    fn parses_real_shaped_coingecko_contract_response() {
        let body = serde_json::json!({
            "id": "example-coin",
            "market_data": {
                "current_price": { "usd": 0.002 },
                "ath": { "usd": 0.01 }
            }
        });
        let view = ContractPriceVsAth::from_json("coins/solana/contract/x", &body).unwrap();
        assert_eq!(view.current_price_usd, 0.002);
        assert_eq!(view.ath_usd, 0.01);
        assert!((view.pct_of_ath - 20.0).abs() < 1e-9);
    }

    #[test]
    fn missing_market_data_is_a_named_error_not_a_panic() {
        let body = serde_json::json!({ "id": "example-coin" });
        let err = ContractPriceVsAth::from_json("coins/solana/contract/x", &body).unwrap_err();
        assert!(matches!(err, GeckoError::MissingField { .. }));
    }

    #[test]
    fn zero_ath_is_rejected_rather_than_divided_by() {
        let body = serde_json::json!({
            "market_data": {
                "current_price": { "usd": 1.0 },
                "ath": { "usd": 0.0 }
            }
        });
        let err = ContractPriceVsAth::from_json("coins/solana/contract/x", &body).unwrap_err();
        assert!(matches!(err, GeckoError::MissingField { .. }));
    }
}
