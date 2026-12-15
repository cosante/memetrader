//! CoinGecko market data inside Parabolic's launch and trade tools:
//! `parabolic_coingecko_market`, and the `coingecko` block that
//! `parabolic_agent_policy`, `parabolic_vet_mint` and `parabolic_stats`
//! attach. All of it is `gecko_analytics::fetch_token_market` (Onchain
//! DEX API with `COINGECKO_API_KEY`, keyless contract lookup without),
//! so the Trading and Analytics entries read CoinGecko the same way.
//! Read-only: CoinGecko indexes mainnet, so on devnet a launch is simply
//! not indexed and the block says so.

use anyhow::Result;
use gecko_analytics::{fetch_token_market, GeckoClient, GeckoError, ATTRIBUTION};
use serde_json::{json, Value};

use crate::tools::{arg_key, Ctx};

const DEFAULT_MIN_LIQUIDITY_USD: f64 = 10_000.0;
const USER_AGENT: &str = "parabolic-mcp/0.1 (Solana launch and trade tools for AI assistants)";

/// `parabolic_coingecko_market`.
pub async fn coingecko_market(_ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?.to_string();
    let floor = args
        .get("min_liquidity_usd")
        .and_then(Value::as_f64)
        .unwrap_or(DEFAULT_MIN_LIQUIDITY_USD);
    Ok(market_json_with_floor(&mint, floor).await)
}

/// The `coingecko` block other tools attach, at the default floor.
/// Never fails: an unindexed mint or an API error becomes a block that
/// says so, because market data must not break a chain verdict.
pub async fn market_json(mint: &str) -> Value {
    market_json_with_floor(mint, DEFAULT_MIN_LIQUIDITY_USD).await
}

async fn market_json_with_floor(mint: &str, floor: f64) -> Value {
    let client = GeckoClient::with_user_agent(USER_AGENT);
    match fetch_token_market(&client, mint).await {
        Ok(m) => {
            let cautions = m.cautions(floor);
            let net_buyers_h1 = m.net_buyers_h1();
            let mut out = serde_json::to_value(&m).unwrap_or(Value::Null);
            out["indexed"] = json!(true);
            out["cautions"] = json!(cautions);
            out["net_buyers_h1"] = json!(net_buyers_h1);
            out["min_liquidity_usd"] = json!(floor);
            out
        }
        Err(GeckoError::BadStatus { status: 404, .. }) => json!({
            "mint": mint,
            "indexed": false,
            "reason": "CoinGecko has not indexed this mint yet (new bonding-curve coins appear once they trade on a tracked pool; devnet mints never do)",
            "attribution": ATTRIBUTION,
        }),
        Err(e) => json!({
            "mint": mint,
            "indexed": false,
            "reason": format!("CoinGecko unavailable: {e}"),
            "attribution": ATTRIBUTION,
        }),
    }
}
