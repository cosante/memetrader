//! Jito request bodies match the official shape — confirmed live against
//! the real public mainnet Block Engine on 2026-11-17 (see `src/jito.rs`
//! for the exact confirming calls and responses this test's mocks
//! mirror).

use lander::jito::JitoClient;
use types::Mode;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn send_transaction_posts_the_official_request_shape() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v1/transactions"))
        .and(body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "sendTransaction",
            "params": ["ZmFrZS1zaWduZWQtdHg=", { "encoding": "base64" }],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": "1".repeat(64),
        })))
        .mount(&server)
        .await;

    let client = JitoClient::new(server.uri());
    let signature = client
        .send_transaction(Mode::Live, "ZmFrZS1zaWduZWQtdHg=")
        .await
        .unwrap();
    assert_eq!(signature, Some("1".repeat(64)));
}

#[tokio::test]
async fn send_bundle_posts_the_official_request_shape() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v1/bundles"))
        .and(body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "sendBundle",
            "params": [["ZmFrZS1zaWduZWQtdHg="], { "encoding": "base64" }],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": "c6c3a5b9-28cb-4d8a-93f9-83a9cfaba749",
        })))
        .mount(&server)
        .await;

    let client = JitoClient::new(server.uri());
    let bundle_id = client
        .send_bundle(Mode::Live, &["ZmFrZS1zaWduZWQtdHg=".to_string()])
        .await
        .unwrap();
    assert_eq!(
        bundle_id,
        Some("c6c3a5b9-28cb-4d8a-93f9-83a9cfaba749".to_string())
    );
}

#[tokio::test]
async fn get_tip_accounts_posts_the_official_request_shape() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v1/bundles"))
        .and(body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getTipAccounts",
            "params": [],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": lander::tips::KNOWN_TIP_ACCOUNTS,
        })))
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let accounts = lander::tips::fetch_tip_accounts(&http, &server.uri())
        .await
        .unwrap();
    assert_eq!(accounts.len(), lander::tips::KNOWN_TIP_ACCOUNTS.len());
}
