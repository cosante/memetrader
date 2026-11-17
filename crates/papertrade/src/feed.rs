//! Public, read-only market-data feeds. Every implementation here only
//! issues GET requests against a public endpoint that needs no API key
//! and no signature — this crate cannot send a transaction and does not
//! depend on `signer`, `rpc`'s send path, or `keystore`.

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::error::{PaperError, PaperResult};

/// One observed public price point for a mint, in plain USD (not
/// [`types::UsdMicros`]) because it comes straight off a public HTTP API
/// that returns floating-point USD — the engine converts at the boundary
/// where it turns a tick into a [`types::Fill`].
#[derive(Debug, Clone, PartialEq)]
pub struct MarketTick {
    pub mint: String,
    pub price_usd: f64,
    pub observed_at: DateTime<Utc>,
}

/// Source of price ticks for the paper engine, live or replayed. Kept as a
/// trait so the engine never cares whether a tick came from a real public
/// API or a fixture file.
pub trait PriceFeed {
    fn next_tick(&mut self) -> PaperResult<Option<MarketTick>>;
}

/// Replays a fixed, in-memory sequence of ticks — used by `evalkit`'s
/// backtester and by this crate's own unit tests. Never touches the
/// network.
pub struct FixtureFeed {
    ticks: std::vec::IntoIter<MarketTick>,
}

impl FixtureFeed {
    pub fn new(ticks: Vec<MarketTick>) -> Self {
        Self {
            ticks: ticks.into_iter(),
        }
    }
}

impl PriceFeed for FixtureFeed {
    fn next_tick(&mut self) -> PaperResult<Option<MarketTick>> {
        Ok(self.ticks.next())
    }
}

/// Real shape of `https://api.jup.ag/price/v3`'s response: a flat map from
/// mint address straight to a price entry (no `data` wrapper, unlike the
/// now-retired v2 endpoint this crate originally targeted — confirmed
/// against the live API, not just the docs, while building this crate).
#[derive(Debug, Deserialize)]
struct JupiterPriceEntry {
    #[serde(rename = "usdPrice")]
    usd_price: f64,
}

/// Polls Jupiter's public price API (`https://api.jup.ag/price/v3`), which
/// needs no API key and returns a quote-implied USD price for a mint. Pure
/// read: one GET per [`JupiterPriceFeed::fetch`] call. The base URL is
/// overridable so tests can point it at a local mock server instead of the
/// real network.
pub struct JupiterPriceFeed {
    client: reqwest::Client,
    base_url: String,
}

impl JupiterPriceFeed {
    pub fn new() -> Self {
        Self::with_base_url("https://api.jup.ag/price/v3")
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    /// Fetches the current public price for one mint. Read-only HTTP GET;
    /// never signs, never sends a transaction, never needs a key.
    pub async fn fetch(&self, mint: &str) -> PaperResult<MarketTick> {
        let url = format!("{}?ids={}", self.base_url, mint);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| PaperError::Feed(format!("request failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(PaperError::Feed(format!(
                "non-success status: {}",
                resp.status()
            )));
        }
        let parsed: std::collections::HashMap<String, JupiterPriceEntry> = resp
            .json()
            .await
            .map_err(|e| PaperError::Feed(format!("bad json: {e}")))?;
        let entry = parsed
            .get(mint)
            .ok_or_else(|| PaperError::Feed(format!("no price entry for mint {mint}")))?;
        Ok(MarketTick {
            mint: mint.to_string(),
            price_usd: entry.usd_price,
            observed_at: Utc::now(),
        })
    }
}

impl Default for JupiterPriceFeed {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_feed_replays_in_order() {
        let t0 = Utc::now();
        let ticks = vec![
            MarketTick {
                mint: "MintA".into(),
                price_usd: 1.0,
                observed_at: t0,
            },
            MarketTick {
                mint: "MintA".into(),
                price_usd: 1.1,
                observed_at: t0,
            },
        ];
        let mut feed = FixtureFeed::new(ticks);
        assert_eq!(feed.next_tick().unwrap().unwrap().price_usd, 1.0);
        assert_eq!(feed.next_tick().unwrap().unwrap().price_usd, 1.1);
        assert!(feed.next_tick().unwrap().is_none());
    }

    #[tokio::test]
    async fn jupiter_feed_parses_mock_response() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "SoMeMint111": {
                    "createdAt": "2024-06-05T08:55:25.527Z",
                    "liquidity": 1_000_000.0,
                    "usdPrice": 0.0001234,
                    "blockId": 1,
                    "decimals": 6,
                    "priceChange24h": 0.0
                }
            })))
            .mount(&server)
            .await;

        let feed = JupiterPriceFeed::with_base_url(server.uri());
        let tick = feed.fetch("SoMeMint111").await.unwrap();
        assert_eq!(tick.mint, "SoMeMint111");
        assert!((tick.price_usd - 0.0001234).abs() < 1e-12);
    }

    #[tokio::test]
    async fn jupiter_feed_errors_on_missing_mint() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(&server)
            .await;

        let feed = JupiterPriceFeed::with_base_url(server.uri());
        let err = feed.fetch("Missing111").await.unwrap_err();
        assert!(matches!(err, PaperError::Feed(_)));
    }
}
