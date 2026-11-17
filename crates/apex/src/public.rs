//! Tickers, instruments, and funding via ApeX Omni's official *public*
//! REST endpoints. No key, no signature, no auth header anywhere in
//! this module — [`ApexPublicClient`] is safe to construct and use
//! from any process, including a dashboard that never unlocks the
//! keystore.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use types::{UsdMicros, Venue};
use venues::{HttpClient, RateLimiters, RequestSpec, Ticker, VenueConfig};

use crate::error::{ApexError, ApexResult};
use crate::ApexFunding;

/// One ApeX Omni perp market's trading rules. `tick_size_usd_micros`/
/// `min_order_size_contracts` bound what [`crate::orders::ApexOrder`]
/// may legally submit; `symbol` matches `types::PerpIntent::symbol`'s
/// own free-form shape (e.g. `"BTC-USD"`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub struct ApexInstrument {
    pub symbol: String,
    pub tick_size_usd_micros: UsdMicros,
    pub min_order_size_contracts: u64,
    /// Whole-number max leverage this instrument permits (ApeX Omni
    /// publishes this per-symbol; `positions::PerpPosition::open`'s own
    /// `leverage` argument must never exceed it).
    pub max_leverage: f64,
}

/// Raw wire shape for one instrument row. Kept private and converted
/// into [`ApexInstrument`] immediately — nothing downstream of
/// [`ApexPublicClient::instruments`] ever sees ApeX's own field names.
#[derive(Debug, Deserialize)]
struct RawInstrument {
    symbol: String,
    tick_size: f64,
    min_order_size: f64,
    max_leverage: f64,
}

#[derive(Debug, Deserialize)]
struct RawInstrumentsResponse {
    data: Vec<RawInstrument>,
}

#[derive(Debug, Deserialize)]
struct RawTicker {
    symbol: String,
    last_price: f64,
    #[serde(default)]
    bid_price: Option<f64>,
    #[serde(default)]
    ask_price: Option<f64>,
    #[serde(default)]
    volume_24h: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct RawTickerResponse {
    data: RawTicker,
}

#[derive(Debug, Deserialize)]
struct RawFunding {
    symbol: String,
    funding_rate: f64,
    next_funding_at_unix_ms: i64,
    mark_price: f64,
}

#[derive(Debug, Deserialize)]
struct RawFundingResponse {
    data: RawFunding,
}

fn usd_micros_from_f64(field: &'static str, value: f64) -> ApexResult<UsdMicros> {
    UsdMicros::from_usd(value).map_err(|_| {
        ApexError::InvalidOrder(format!(
            "field {field:?} value {value} is not a valid USD amount"
        ))
    })
}

/// The public-data half of the ApeX Omni client. Talks only to the
/// hosts named in [`venues::DEFAULT_HOST_ALLOWLIST`]
/// (`api.omni.apex.exchange`, `testnet-api.omni.apex.exchange`) via
/// [`venues::HttpClient`], which itself applies this venue's rate
/// budget (see `crate::rate`) before every request.
pub struct ApexPublicClient {
    http: HttpClient,
}

impl ApexPublicClient {
    pub fn new(config: &crate::ApexConfig, limiters: Arc<RateLimiters>) -> ApexResult<Self> {
        let venue_config = VenueConfig::new(Venue::ApexOmni, config.rest_base_url.clone())
            .with_ws(config.ws_public_url.clone());
        Ok(Self {
            http: HttpClient::new(&venue_config, limiters)?,
        })
    }

    /// Builds directly against an already-open `HttpClient` — used by
    /// [`crate::ApexOmniClient::new`] so the public and private halves
    /// can share one process's rate-limit bookkeeping where the caller
    /// wants that.
    pub fn from_http_client(http: HttpClient) -> Self {
        Self { http }
    }

    /// Every tradable perp market and its trading rules.
    pub async fn instruments(&self) -> ApexResult<Vec<ApexInstrument>> {
        let response: RawInstrumentsResponse =
            self.http.send_json(RequestSpec::get("v3/symbols")).await?;
        response
            .data
            .into_iter()
            .map(|raw| {
                Ok(ApexInstrument {
                    symbol: raw.symbol,
                    tick_size_usd_micros: usd_micros_from_f64("tick_size", raw.tick_size)?,
                    min_order_size_contracts: raw.min_order_size.max(0.0).round() as u64,
                    max_leverage: raw.max_leverage,
                })
            })
            .collect()
    }

    /// `symbol`'s current top-of-book/last-trade snapshot.
    pub async fn ticker(&self, symbol: &str) -> ApexResult<Ticker> {
        let response: RawTickerResponse = self
            .http
            .send_json(RequestSpec::get("v3/ticker").query("symbol", symbol))
            .await?;
        let raw = response.data;
        Ok(Ticker {
            venue: Venue::ApexOmni,
            symbol: raw.symbol,
            last_price_usd: raw.last_price,
            bid_price_usd: raw.bid_price,
            ask_price_usd: raw.ask_price,
            volume_24h_usd: raw.volume_24h,
            observed_at: Utc::now(),
            observed_slot: None,
        })
    }

    /// `symbol`'s current funding snapshot.
    pub async fn funding(&self, symbol: &str) -> ApexResult<ApexFunding> {
        let response: RawFundingResponse = self
            .http
            .send_json(RequestSpec::get("v3/funding").query("symbol", symbol))
            .await?;
        let raw = response.data;
        let next_funding_at = DateTime::<Utc>::from_timestamp_millis(raw.next_funding_at_unix_ms)
            .ok_or_else(|| {
            ApexError::InvalidOrder(format!(
                "funding response for {symbol:?} had an out-of-range timestamp"
            ))
        })?;
        Ok(ApexFunding {
            symbol: raw.symbol,
            funding_rate: raw.funding_rate,
            next_funding_at,
            mark_price_usd_micros: usd_micros_from_f64("mark_price", raw.mark_price)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn client_against(server: &MockServer) -> ApexPublicClient {
        let config = crate::ApexConfig::testnet()
            .with_rest_base_url(url::Url::parse(&server.uri()).unwrap());
        ApexPublicClient::new(&config, Arc::new(RateLimiters::new())).unwrap()
    }

    #[tokio::test]
    async fn instruments_parses_a_fixture_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/symbols"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [
                    {"symbol": "BTC-USD", "tick_size": 0.5, "min_order_size": 0.001, "max_leverage": 50.0},
                ]
            })))
            .mount(&server)
            .await;

        let client = client_against(&server).await;
        let instruments = client.instruments().await.unwrap();
        assert_eq!(instruments.len(), 1);
        assert_eq!(instruments[0].symbol, "BTC-USD");
        assert_eq!(instruments[0].max_leverage, 50.0);
    }

    #[tokio::test]
    async fn ticker_parses_a_fixture_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/ticker"))
            .and(query_param("symbol", "BTC-USD"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"symbol": "BTC-USD", "last_price": 65000.0, "bid_price": 64990.0, "ask_price": 65010.0, "volume_24h": 1_000_000.0}
            })))
            .mount(&server)
            .await;

        let client = client_against(&server).await;
        let ticker = client.ticker("BTC-USD").await.unwrap();
        assert_eq!(ticker.venue, Venue::ApexOmni);
        assert_eq!(ticker.last_price_usd, 65000.0);
    }

    #[tokio::test]
    async fn funding_parses_a_fixture_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/funding"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"symbol": "BTC-USD", "funding_rate": 0.0001, "next_funding_at_unix_ms": 1_700_003_600_000i64, "mark_price": 65005.0}
            })))
            .mount(&server)
            .await;

        let client = client_against(&server).await;
        let funding = client.funding("BTC-USD").await.unwrap();
        assert_eq!(funding.symbol, "BTC-USD");
        assert_eq!(funding.funding_rate, 0.0001);
    }

    #[tokio::test]
    async fn a_non_success_status_becomes_an_apex_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/ticker"))
            .respond_with(ResponseTemplate::new(503).set_body_string("down for maintenance"))
            .mount(&server)
            .await;

        let client = client_against(&server).await;
        assert!(client.ticker("BTC-USD").await.is_err());
    }
}
