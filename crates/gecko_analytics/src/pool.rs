//! Typed view of one CoinGecko Onchain DEX "pool" record, parsed from
//! `GET /api/v3/onchain/networks/{network}/trending_pools` (or any other
//! Onchain DEX endpoint shaped the same way). Parsing is tolerant: a
//! missing or unparseable field becomes `None` on the typed struct
//! rather than failing the whole response — one bad pool in a page of
//! twenty must never blank the report (see `tests/parses_real_fixture.rs`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One pool, with only the fields [`crate::score`] actually uses.
/// Every `Option` here really can be `None` in live CoinGecko data —
/// the API does not promise every field on every pool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoolSnapshot {
    pub id: String,
    pub address: String,
    pub name: String,
    pub dex: Option<String>,
    pub base_token_symbol: Option<String>,
    pub pool_created_at: Option<String>,
    pub fdv_usd: Option<f64>,
    pub reserve_in_usd: Option<f64>,
    pub volume_usd_h1: Option<f64>,
    pub volume_usd_h24: Option<f64>,
    pub price_change_pct_m5: Option<f64>,
    pub price_change_pct_h1: Option<f64>,
    pub price_change_pct_h24: Option<f64>,
    pub buyers_h1: Option<u64>,
    pub sellers_h1: Option<u64>,
}

fn parse_f64(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::String(s)) => s.parse::<f64>().ok(),
        Some(Value::Number(n)) => n.as_f64(),
        _ => None,
    }
}

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.parse::<u64>().ok(),
        _ => None,
    }
}

impl PoolSnapshot {
    /// Parses one `data[]` entry of a CoinGecko Onchain DEX response.
    /// Returns `None` only if the record is missing its `id`/`address`
    /// entirely — every other field degrades to `None` instead of
    /// failing the parse, per this module's own doc comment.
    pub fn from_json(entry: &Value) -> Option<Self> {
        let id = entry.get("id")?.as_str()?.to_string();
        let attrs = entry.get("attributes")?;
        let address = attrs.get("address")?.as_str()?.to_string();
        let name = attrs
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();

        let dex = entry
            .get("relationships")
            .and_then(|r| r.get("dex"))
            .and_then(|d| d.get("data"))
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);

        let base_token_symbol = name.split(" / ").next().map(str::to_string);

        let price_change = attrs.get("price_change_percentage");
        let txns_h1 = attrs.get("transactions").and_then(|t| t.get("h1"));
        let volume = attrs.get("volume_usd");

        Some(Self {
            id,
            address,
            name,
            dex,
            base_token_symbol,
            pool_created_at: attrs
                .get("pool_created_at")
                .and_then(Value::as_str)
                .map(str::to_string),
            fdv_usd: parse_f64(attrs.get("fdv_usd")),
            reserve_in_usd: parse_f64(attrs.get("reserve_in_usd")),
            volume_usd_h1: parse_f64(volume.and_then(|v| v.get("h1"))),
            volume_usd_h24: parse_f64(volume.and_then(|v| v.get("h24"))),
            price_change_pct_m5: parse_f64(price_change.and_then(|p| p.get("m5"))),
            price_change_pct_h1: parse_f64(price_change.and_then(|p| p.get("h1"))),
            price_change_pct_h24: parse_f64(price_change.and_then(|p| p.get("h24"))),
            buyers_h1: parse_u64(txns_h1.and_then(|t| t.get("buyers"))),
            sellers_h1: parse_u64(txns_h1.and_then(|t| t.get("sellers"))),
        })
    }

    /// Parses a full `{"data": [...]}` Onchain DEX response page.
    /// Skips any entry that fails to parse rather than failing the
    /// whole page.
    pub fn from_response(body: &Value) -> Vec<Self> {
        body.get("data")
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(Self::from_json).collect())
            .unwrap_or_default()
    }
}
