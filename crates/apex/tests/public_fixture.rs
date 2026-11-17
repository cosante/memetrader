//! "Instruments fixture parses" — `fp-24-apex.md`'s acceptance list
//! names this exact test file. Exercises `apex::public::ApexPublicClient::instruments`
//! end-to-end against a local `wiremock` server standing in for ApeX
//! Omni's own `/v3/symbols` endpoint; never a real network call.

use std::sync::Arc;

use apex::public::ApexPublicClient;
use apex::ApexConfig;
use venues::RateLimiters;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn instruments_fixture_parses_into_well_formed_apex_instruments() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/symbols"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [
                {
                    "symbol": "BTC-USD",
                    "tick_size": 0.5,
                    "min_order_size": 0.001,
                    "max_leverage": 50.0
                },
                {
                    "symbol": "ETH-USD",
                    "tick_size": 0.05,
                    "min_order_size": 0.01,
                    "max_leverage": 25.0
                }
            ]
        })))
        .mount(&server)
        .await;

    let config = ApexConfig::testnet().with_rest_base_url(url::Url::parse(&server.uri()).unwrap());
    let client = ApexPublicClient::new(&config, Arc::new(RateLimiters::new())).unwrap();

    let instruments = client.instruments().await.expect("fixture should parse");
    assert_eq!(instruments.len(), 2);

    let btc = instruments
        .iter()
        .find(|i| i.symbol == "BTC-USD")
        .expect("BTC-USD instrument present");
    assert_eq!(btc.max_leverage, 50.0);
    assert_eq!(btc.min_order_size_contracts, 0); // 0.001 rounds down to 0 whole contracts.

    let eth = instruments
        .iter()
        .find(|i| i.symbol == "ETH-USD")
        .expect("ETH-USD instrument present");
    assert_eq!(eth.max_leverage, 25.0);
}

#[tokio::test]
async fn a_malformed_instruments_fixture_fails_to_parse_rather_than_panicking() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/symbols"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;

    let config = ApexConfig::testnet().with_rest_base_url(url::Url::parse(&server.uri()).unwrap());
    let client = ApexPublicClient::new(&config, Arc::new(RateLimiters::new())).unwrap();

    assert!(client.instruments().await.is_err());
}
