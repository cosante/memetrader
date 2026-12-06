//! The no-send guard, proved two ways:
//!
//! 1. **Compile-time / dependency-level**: this crate's own
//!    `Cargo.toml` names none of `signer`/`keystore`/`kill`/`lander`/
//!    `ix` — the same proof-by-manifest `gecko_analytics` already
//!    established in this workspace (`tests/no_wallet_deps.rs`). If a
//!    later change added one of these as a dependency, this test
//!    fails immediately, before anyone has to notice a new call site.
//! 2. **Runtime**: a full scan-and-trade cycle, run against a mock RPC
//!    server with every request recorded, never shows a
//!    `sendTransaction` (or any other write-shaped) JSON-RPC method —
//!    every single request this engine ever makes is a plain
//!    `getAccountInfo` read or an HTTP `GET`, matching
//!    `apex::tests::paper_no_http_order`'s and
//!    `lander::tests::paper_does_not_send`'s own style of proof for
//!    their paper paths.

use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use shadow::{ShadowConfig, ShadowEngine};

#[test]
fn cargo_toml_names_no_trading_or_signing_crate() {
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("Cargo.toml must exist");
    for forbidden in ["signer", "keystore", "kill", "lander", "ix"] {
        assert!(
            !manifest.contains(&format!("{forbidden} = {{ path")),
            "shadow must not depend on `{forbidden}` — it only ever opens paper positions"
        );
    }
}

#[tokio::test]
async fn a_full_scan_and_mark_cycle_never_sends_a_real_transaction() {
    let rpc_server = MockServer::start().await;
    // Every getAccountInfo call (mint-authority check + pump.fun
    // bonding-curve read) gets a generic "account not found" answer —
    // enough to drive the pipeline through the gate without needing a
    // perfectly-shaped fixture, since this test's only claim is about
    // *which* RPC methods get called, not what they decide.
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {"context": {"slot": 1}, "value": null}
        })))
        .mount(&rpc_server)
        .await;

    let dex_server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"tokenAddress": "11111111111111111111111111111111", "chainId": "solana"}
        ])))
        .mount(&dex_server)
        .await;

    let jup_server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
        .mount(&jup_server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let config = ShadowConfig {
        rpc_http_url: rpc_server.uri(),
        dexscreener_base_url: Some(dex_server.uri()),
        jupiter_base_url: Some(jup_server.uri()),
        data_dir: dir.path().to_path_buf(),
        ..ShadowConfig::default()
    };
    let mut engine = ShadowEngine::new(config).unwrap();
    engine.run_once().await.unwrap();

    // The real assertion: inspect every request this cycle made to the
    // "RPC" server and prove none of them was a write-shaped method.
    let requests = rpc_server.received_requests().await.unwrap();
    assert!(
        !requests.is_empty(),
        "the cycle should have called the RPC mock at least once"
    );
    for req in &requests {
        let body = String::from_utf8_lossy(&req.body);
        for forbidden in ["sendTransaction", "simulateTransaction", "signTransaction"] {
            assert!(
                !body.contains(forbidden),
                "shadow mode must never call {forbidden}, saw body: {body}"
            );
        }
        assert!(
            body.contains("getAccountInfo"),
            "the only RPC method shadow mode should ever call is getAccountInfo, saw: {body}"
        );
    }

    // Still paper-only: whatever this one cycle decided, it's all in
    // this process's own memory and journal, never on-chain.
    assert!(engine.journal().count().unwrap() > 0);
}
