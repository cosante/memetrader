//! FP-35's own acceptance test: "A sample tool matches MCP schema and
//! status." Builds the exact same real `mcp_server::McpServer` once,
//! calls `get_pnl` directly over the stdio JSON-RPC transport
//! (`McpServer::handle_request`) and then over a real HTTP request
//! through this crate's own router (`tower::ServiceExt::oneshot`, no
//! mocked handler, no network socket), and asserts both envelopes carry
//! the same `ok`/`state`/`explanation` shape — the HTTP route is
//! genuinely a twin, not a reimplementation that happens to look similar.

use std::sync::Arc;

use api::{ApiState, ApiToken, AppState};
use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use tower::ServiceExt;

fn test_state(token: &str) -> (tempfile::TempDir, Arc<AppState>) {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("parity.redb");
    std::env::remove_var(api::auth::API_TOKEN_ENV);
    let mut state = api::build_state(db_path.to_str().unwrap()).unwrap();
    state.token = ApiToken::new(token);
    (dir, Arc::new(state))
}

#[tokio::test]
async fn get_pnl_over_http_matches_the_mcp_stdio_envelope_shape() {
    let (_dir, state) = test_state("parity-token");

    // The exact same tool call the stdio transport would answer, over
    // the exact same `McpServer` this HTTP route wraps.
    let raw = state.mcp().handle_request(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_pnl"}}"#,
    );
    let mcp_response: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let mcp_envelope = &mcp_response["result"];

    let router = api::build_router(state);
    let response = router
        .oneshot(
            Request::builder()
                .uri("/v1/tools/get_pnl")
                .header(header::AUTHORIZATION, "Bearer parity-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let http_envelope: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(http_envelope["ok"], mcp_envelope["ok"]);
    assert!(http_envelope.get("state").is_some());
    assert!(http_envelope.get("explanation").is_some());
    assert_eq!(
        http_envelope["state"]["cash_usd_micros"],
        mcp_envelope["state"]["cash_usd_micros"]
    );
}

#[tokio::test]
async fn an_unauthorized_call_never_reaches_the_real_tool() {
    let (_dir, state) = test_state("parity-token");
    let router = api::build_router(state);

    let response = router
        .oneshot(
            Request::builder()
                .uri("/v1/tools/get_pnl")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn health_is_reachable_with_no_token_at_all() {
    let (_dir, state) = test_state("parity-token");
    let router = api::build_router(state);

    let response = router
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}
