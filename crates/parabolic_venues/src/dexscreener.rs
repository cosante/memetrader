//! DexScreener's public API (`api.dexscreener.com`, no key, 300 req/min
//! on the pair endpoints). Gives every pool a token trades in, the DEX
//! id DexScreener assigns (`pumpfun`, `meteora`, `pumpswap`, ...),
//! liquidity, volume and the page URL people share.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://api.dexscreener.com";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TokenRef {
    pub address: String,
    pub symbol: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    pub chain_id: String,
    pub dex_id: String,
    pub url: String,
    pub pair_address: String,
    #[serde(default)]
    pub labels: Vec<String>,
    pub base_token: TokenRef,
    pub quote_token: TokenRef,
    pub price_usd: Option<String>,
    pub liquidity: Option<serde_json::Value>,
    pub volume: Option<serde_json::Value>,
    pub market_cap: Option<f64>,
    pub pair_created_at: Option<i64>,
}

impl Pair {
    pub fn liquidity_usd(&self) -> f64 {
        self.liquidity
            .as_ref()
            .and_then(|l| l.get("usd"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0)
    }
}

/// Every Solana pool DexScreener tracks for `mint`, deepest first.
pub async fn pairs(http: &reqwest::Client, mint: &str) -> Result<Vec<Pair>> {
    let mut pairs: Vec<Pair> = http
        .get(format!("{BASE}/token-pairs/v1/solana/{mint}"))
        .send()
        .await
        .context("DexScreener API")?
        .error_for_status()?
        .json()
        .await
        .context("DexScreener API: unexpected body")?;
    pairs.sort_by(|a, b| b.liquidity_usd().total_cmp(&a.liquidity_usd()));
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_real_pair_row() {
        let body = r#"[{"chainId":"solana","dexId":"pumpfun",
          "url":"https://dexscreener.com/solana/avkmmuuv6uvz7xwcrlxutl4mfhqy26i78kqhnsztpuli",
          "pairAddress":"AVkMmuuV6uVz7XwcRLxutL4MFHQY26i78kqHNSZtpULi",
          "baseToken":{"address":"F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump","name":"MOONCAT","symbol":"MCAT$"},
          "quoteToken":{"address":"So11111111111111111111111111111111111111112","symbol":"SOL"},
          "priceUsd":"0.0000002709","liquidity":{"usd":291.3}}]"#;
        let p: Vec<Pair> = serde_json::from_str(body).unwrap();
        assert_eq!(p[0].dex_id, "pumpfun");
        assert!((p[0].liquidity_usd() - 291.3).abs() < 1e-9);
    }
}
