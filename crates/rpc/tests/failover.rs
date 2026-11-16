//! Primary failure fails over to secondary in a mock.

use rpc::{AccountFetcher, Endpoint, Pool, RpcKind, RpcPool};
use solana_sdk::pubkey::Pubkey;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn primary_down_secondary_mocked_still_succeeds() {
    let secondary_server = MockServer::start().await;
    let pubkey = Pubkey::new_unique();

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "context": { "slot": 10 },
                "value": {
                    "lamports": 42,
                    "owner": "11111111111111111111111111111111",
                    "data": ["", "base64"],
                    "executable": false,
                    "rentEpoch": 0,
                },
            },
        })))
        .mount(&secondary_server)
        .await;

    // `primary` points at a port nothing listens on, so it is guaranteed
    // to fail every attempt; `secondary` is the real (local, mocked)
    // server above.
    let pool = Pool::new(vec![
        Endpoint::new("primary", "http://127.0.0.1:1", None, RpcKind::Local, 0),
        Endpoint::new("secondary", secondary_server.uri(), None, RpcKind::Local, 1),
    ]);

    let account = pool.get_account(&pubkey).await.unwrap();
    assert!(account.is_some());
    assert_eq!(account.unwrap().lamports, 42);

    // Failover should have recorded a failure against `primary` and a
    // success against `secondary`.
    let health: std::collections::HashMap<String, rpc::EndpointHealth> = pool
        .endpoint_health()
        .into_iter()
        .map(|h| (h.name.clone(), h))
        .collect();
    assert!(health["primary"].consecutive_failures > 0);
    assert_eq!(health["secondary"].consecutive_failures, 0);

    let metrics = pool.endpoint_metrics();
    assert!(metrics["primary"].failures_total > 0);
    assert_eq!(metrics["secondary"].successes_total, 1);
}

#[tokio::test]
async fn all_endpoints_down_reports_all_endpoints_failed() {
    let pool = Pool::new(vec![
        Endpoint::new("a", "http://127.0.0.1:1", None, RpcKind::Local, 0),
        Endpoint::new("b", "http://127.0.0.1:2", None, RpcKind::Local, 1),
    ]);

    let pubkey = Pubkey::new_unique();
    let result = pool.get_account(&pubkey).await;
    assert!(matches!(
        result,
        Err(rpc::RpcError::AllEndpointsFailed { .. })
    ));
}
