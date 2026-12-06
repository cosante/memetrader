//! Typed view of one CoinGecko `/coins/markets` record — the genuinely
//! keyless path (see `client.rs`'s doc comment). Coin-level, not
//! pool-level: no onchain liquidity, no buyer/seller counts, but real,
//! live price/volume/market-cap/ATH data for every coin in a category.
//! Same tolerant-parse philosophy as [`crate::pool::PoolSnapshot`]: a
//! missing field becomes `None`, never a failed parse.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoinMarketSnapshot {
    pub id: String,
    pub symbol: String,
    pub name: String,
    pub current_price: Option<f64>,
    pub market_cap: Option<f64>,
    pub fully_diluted_valuation: Option<f64>,
    pub total_volume: Option<f64>,
    pub high_24h: Option<f64>,
    pub low_24h: Option<f64>,
    pub price_change_percentage_24h: Option<f64>,
    /// Already a percentage, already signed negative for a drawdown —
    /// CoinGecko computes this one for us.
    pub ath_change_percentage: Option<f64>,
}

fn as_f64(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

impl CoinMarketSnapshot {
    pub fn from_json(entry: &Value) -> Option<Self> {
        let id = entry.get("id")?.as_str()?.to_string();
        let symbol = entry
            .get("symbol")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();

        Some(Self {
            id,
            symbol,
            name,
            current_price: as_f64(entry.get("current_price")),
            market_cap: as_f64(entry.get("market_cap")),
            fully_diluted_valuation: as_f64(entry.get("fully_diluted_valuation")),
            total_volume: as_f64(entry.get("total_volume")),
            high_24h: as_f64(entry.get("high_24h")),
            low_24h: as_f64(entry.get("low_24h")),
            price_change_percentage_24h: as_f64(entry.get("price_change_percentage_24h")),
            ath_change_percentage: as_f64(entry.get("ath_change_percentage")),
        })
    }

    /// Parses a full `/coins/markets` response: a bare JSON array, one
    /// object per coin (unlike the Onchain DEX API's `{"data": [...]}`
    /// envelope). Skips any entry that fails to parse.
    pub fn from_response(body: &Value) -> Vec<Self> {
        body.as_array()
            .map(|entries| entries.iter().filter_map(Self::from_json).collect())
            .unwrap_or_default()
    }
}
