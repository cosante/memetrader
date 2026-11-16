//! API token query params are redacted.

use rpc::config::endpoints_from_pairs;
use rpc::{AccountFetcher, Endpoint, Pool, RpcKind};
use solana_sdk::pubkey::Pubkey;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FAKE_API_KEY: &str = "totally-secret-token-should-never-appear";

#[test]
fn endpoint_config_debug_never_prints_the_api_key() {
    let configs = endpoints_from_pairs(vec![(
        "RPC_URL_PRIMARY".to_string(),
        format!("https://rpc.example/v1?api-key={FAKE_API_KEY}"),
    )]);
    let rendered = format!("{:?}", configs[0]);
    assert!(!rendered.contains(FAKE_API_KEY));
}

#[test]
fn pool_endpoint_debug_never_prints_the_api_key() {
    let endpoint = Endpoint::new(
        "primary",
        format!("https://rpc.example/v1?api-key={FAKE_API_KEY}"),
        Some(format!("wss://rpc.example/v1?api-key={FAKE_API_KEY}")),
        RpcKind::Dedicated,
        0,
    );
    let rendered = format!("{endpoint:?}");
    assert!(!rendered.contains(FAKE_API_KEY));
}

#[tokio::test]
async fn an_rpc_error_message_never_contains_the_api_key_even_though_the_url_has_it() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": { "code": -32602, "message": "invalid params" },
        })))
        .mount(&server)
        .await;

    let keyed_url = format!("{}?api-key={FAKE_API_KEY}", server.uri());
    let pool = Pool::new(vec![Endpoint::new(
        "primary",
        keyed_url,
        None,
        RpcKind::Dedicated,
        0,
    )]);

    let pubkey = Pubkey::new_unique();
    let error = pool.get_account(&pubkey).await.unwrap_err();
    let rendered = error.to_string();

    assert!(!rendered.contains(FAKE_API_KEY));
    // The endpoint's own *name* is fine to show; the URL/key is not.
    assert!(rendered.contains("primary"));
}
