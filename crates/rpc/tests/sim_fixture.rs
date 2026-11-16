//! Simulate parses a fixture.

use rpc::{Endpoint, Pool, RpcKind, Simulator};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn simulate_parses_a_successful_fixture() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "context": { "slot": 999 },
                "value": {
                    "err": null,
                    "logs": [
                        "Program 11111111111111111111111111111111 invoke [1]",
                        "Program 11111111111111111111111111111111 success",
                    ],
                    "unitsConsumed": 600,
                },
            },
        })))
        .mount(&server)
        .await;

    let pool = Pool::new(vec![Endpoint::new(
        "primary",
        server.uri(),
        None,
        RpcKind::Local,
        0,
    )]);

    let sim = pool
        .simulate_transaction("ZmFrZS1zaWduZWQtdHg=")
        .await
        .unwrap();
    assert!(sim.success);
    assert_eq!(sim.units_consumed, Some(600));
    assert_eq!(sim.logs.len(), 2);
    assert_eq!(sim.endpoint, "primary");
}

#[tokio::test]
async fn simulate_parses_a_failing_fixture() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "context": { "slot": 1000 },
                "value": {
                    "err": { "InstructionError": [0, "Custom"] },
                    "logs": ["Program failed"],
                    "unitsConsumed": 200,
                },
            },
        })))
        .mount(&server)
        .await;

    let pool = Pool::new(vec![Endpoint::new(
        "primary",
        server.uri(),
        None,
        RpcKind::Local,
        0,
    )]);

    let sim = pool
        .simulate_transaction("ZmFrZS1zaWduZWQtdHg=")
        .await
        .unwrap();
    assert!(!sim.success);
    assert!(sim.error.is_some());
}
