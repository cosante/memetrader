//! [`TokenMarket`]: one Solana mint's live market as CoinGecko sees it —
//! price, FDV, market cap, 24h volume, total liquidity and its deepest
//! pools — for callers that hold only a mint address (Parabolic's
//! launch and trade tools). [`fetch_token_market`] uses the Onchain DEX
//! API when `COINGECKO_API_KEY` is set and falls back to the keyless
//! `/coins/{platform}/contract/{mint}` lookup otherwise, and says which
//! one answered in [`TokenMarket::source`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::GeckoClient;
use crate::error::{GeckoError, GeckoResult};
use crate::pool::PoolSnapshot;

/// CoinGecko's attribution line, shown with every number this module returns.
pub const ATTRIBUTION: &str = "Data by CoinGecko API (https://www.coingecko.com/en/api)";

/// Pools kept per token: enough to see where liquidity sits.
const MAX_POOLS: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenMarket {
    pub mint: String,
    /// `"coingecko_onchain"` or `"coingecko_contract"` (keyless fallback).
    pub source: String,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub coingecko_coin_id: Option<String>,
    pub price_usd: Option<f64>,
    pub fdv_usd: Option<f64>,
    pub market_cap_usd: Option<f64>,
    pub volume_usd_h24: Option<f64>,
    /// Sum of pool reserves CoinGecko indexes for the token (onchain only).
    pub liquidity_usd: Option<f64>,
    pub pools: Vec<PoolSnapshot>,
    pub attribution: &'static str,
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::String(s)) => s.parse::<f64>().ok(),
        Some(Value::Number(n)) => n.as_f64(),
        _ => None,
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_string)
}

impl TokenMarket {
    /// From `/onchain/networks/solana/tokens/{mint}` plus its `/pools` page.
    pub fn from_onchain(mint: &str, token: &Value, pools: Option<&Value>) -> GeckoResult<Self> {
        let endpoint = format!("onchain/networks/solana/tokens/{mint}");
        let a = token
            .pointer("/data/attributes")
            .ok_or_else(|| GeckoError::MissingField {
                endpoint: endpoint.clone(),
                field: "data.attributes".into(),
            })?;
        let mut pool_list = pools.map(PoolSnapshot::from_response).unwrap_or_default();
        pool_list.truncate(MAX_POOLS);
        Ok(Self {
            mint: mint.to_string(),
            source: "coingecko_onchain".into(),
            name: text(a.get("name")),
            symbol: text(a.get("symbol")),
            coingecko_coin_id: text(a.get("coingecko_coin_id")),
            price_usd: num(a.get("price_usd")),
            fdv_usd: num(a.get("fdv_usd")),
            market_cap_usd: num(a.get("market_cap_usd")),
            volume_usd_h24: num(a.pointer("/volume_usd/h24")),
            liquidity_usd: num(a.get("total_reserve_in_usd")),
            pools: pool_list,
            attribution: ATTRIBUTION,
        })
    }

    /// From the keyless `/coins/solana/contract/{mint}` response.
    pub fn from_contract(mint: &str, body: &Value) -> GeckoResult<Self> {
        let md = body.get("market_data").ok_or_else(|| GeckoError::MissingField {
            endpoint: format!("coins/solana/contract/{mint}"),
            field: "market_data".into(),
        })?;
        Ok(Self {
            mint: mint.to_string(),
            source: "coingecko_contract".into(),
            name: text(body.get("name")),
            symbol: text(body.get("symbol")),
            coingecko_coin_id: text(body.get("id")),
            price_usd: num(md.pointer("/current_price/usd")),
            fdv_usd: num(md.pointer("/fully_diluted_valuation/usd")),
            market_cap_usd: num(md.pointer("/market_cap/usd")),
            volume_usd_h24: num(md.pointer("/total_volume/usd")),
            liquidity_usd: None,
            pools: Vec::new(),
            attribution: ATTRIBUTION,
        })
    }

    /// Buyers minus sellers across the kept pools in the last hour, or
    /// `None` when no pool reports both counts.
    pub fn net_buyers_h1(&self) -> Option<i64> {
        let mut seen = false;
        let mut net = 0i64;
        for p in &self.pools {
            if let (Some(b), Some(s)) = (p.buyers_h1, p.sellers_h1) {
                seen = true;
                net += b as i64 - s as i64;
            }
        }
        seen.then_some(net)
    }

    /// Plain-language warnings a trading agent should read before a buy.
    /// Thresholds are fixed and stated in each line.
    pub fn cautions(&self, min_liquidity_usd: f64) -> Vec<String> {
        let mut out = Vec::new();
        match self.liquidity_usd {
            Some(l) if l < min_liquidity_usd => out.push(format!(
                "CoinGecko liquidity ${l:.0} is under the ${min_liquidity_usd:.0} floor"
            )),
            None if self.source == "coingecko_onchain" => {
                out.push("CoinGecko reports no pool liquidity for this mint".into())
            }
            _ => {}
        }
        if let (Some(v), Some(l)) = (self.volume_usd_h24, self.liquidity_usd) {
            if l > 0.0 && v / l > 20.0 {
                out.push(format!(
                    "24h volume is {:.0}x liquidity on CoinGecko: churn this high is usually bots or wash trading",
                    v / l
                ));
            }
        }
        if let Some(n) = self.net_buyers_h1() {
            if n < -20 {
                out.push(format!("{} more sellers than buyers in the last hour (CoinGecko)", -n));
            }
        }
        out
    }
}

/// Live market for one Solana mint. Onchain API with a key, else the
/// keyless contract lookup. A mint CoinGecko has not indexed yet (a fresh
/// bonding-curve launch) comes back as `BadStatus { status: 404 }`.
pub async fn fetch_token_market(client: &GeckoClient, mint: &str) -> GeckoResult<TokenMarket> {
    if client.has_api_key() {
        let token = client.onchain_token("solana", mint).await?;
        // Pools are a detail: a failed pools call keeps the token figures.
        let pools = client.onchain_token_pools("solana", mint).await.ok();
        return TokenMarket::from_onchain(mint, &token, pools.as_ref());
    }
    let body = client.contract_raw("solana", mint).await?;
    TokenMarket::from_contract(mint, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn token() -> Value {
        json!({ "data": { "attributes": {
            "name": "Bonk", "symbol": "Bonk", "coingecko_coin_id": "bonk",
            "price_usd": "0.0000018", "fdv_usd": "158702925.8", "market_cap_usd": "158702925.8",
            "total_reserve_in_usd": "1252397.58", "volume_usd": { "h24": "298544.8" }
        }}})
    }

    fn pools() -> Value {
        json!({ "data": [{
            "id": "solana_pool1",
            "attributes": {
                "address": "pool1", "name": "Bonk / SOL", "reserve_in_usd": "174909.1",
                "volume_usd": { "h1": "6117.8", "h24": "128117.4" },
                "transactions": { "h1": { "buyers": 69, "sellers": 114 } }
            },
            "relationships": { "dex": { "data": { "id": "orca" } } }
        }]})
    }

    #[test]
    fn parses_onchain_token_and_pools() {
        let m = TokenMarket::from_onchain("Dez", &token(), Some(&pools())).unwrap();
        assert_eq!(m.source, "coingecko_onchain");
        assert_eq!(m.symbol.as_deref(), Some("Bonk"));
        assert!((m.liquidity_usd.unwrap() - 1_252_397.58).abs() < 0.01);
        assert_eq!(m.pools.len(), 1);
        assert_eq!(m.pools[0].dex.as_deref(), Some("orca"));
        assert_eq!(m.net_buyers_h1(), Some(-45));
        assert_eq!(m.attribution, ATTRIBUTION);
    }

    #[test]
    fn cautions_flag_thin_liquidity_and_sell_pressure() {
        let m = TokenMarket::from_onchain("Dez", &token(), Some(&pools())).unwrap();
        assert!(m.cautions(10_000.0).iter().any(|c| c.contains("more sellers")));
        assert!(m.cautions(5_000_000.0).iter().any(|c| c.contains("under the")));
    }

    #[test]
    fn missing_attributes_is_a_named_error() {
        let err = TokenMarket::from_onchain("x", &json!({}), None).unwrap_err();
        assert!(matches!(err, GeckoError::MissingField { .. }));
    }

    #[test]
    fn parses_keyless_contract_fallback() {
        let body = json!({ "id": "bonk", "name": "Bonk", "symbol": "bonk", "market_data": {
            "current_price": { "usd": 0.0000018 }, "market_cap": { "usd": 1.5e8 },
            "fully_diluted_valuation": { "usd": 1.6e8 }, "total_volume": { "usd": 3.0e5 }
        }});
        let m = TokenMarket::from_contract("Dez", &body).unwrap();
        assert_eq!(m.source, "coingecko_contract");
        assert!(m.liquidity_usd.is_none());
        assert!(m.pools.is_empty());
        assert!(m.cautions(10_000.0).is_empty());
    }
}
