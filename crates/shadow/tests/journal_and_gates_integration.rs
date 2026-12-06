//! End-to-end proof against mocked sources: a real candidate clears a
//! real `risk` check, opens a real (paper) position, a later price
//! drop trips the default exit policy, and every step lands as a real
//! row in the journal. A second scenario proves the fail-closed safety
//! discipline: when the risk-gate RPC call itself errors, the
//! candidate is skipped and journaled, never opened.

use base64::Engine;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use papertrade::CostModel;
use shadow::{ShadowConfig, ShadowEngine};

/// A real, validly-encoded base58 pubkey string — `Pubkey::from_str`
/// (called on every candidate `evaluate_candidate` sees) rejects
/// anything that doesn't decode to exactly 32 bytes, so a human-
/// readable placeholder like `"SafeMint111...1"` is not usable here.
fn safe_mint() -> String {
    solana_pubkey::Pubkey::new_unique().to_string()
}

/// A real, 82-byte legacy SPL Token `Mint` account with neither
/// authority set — the exact layout `spl_token::state::Mint::pack_into_slice`
/// writes (COption<Pubkey> tag=0 for both authorities, so this is byte-
/// for-byte what a real "authorities burned" mint looks like on chain).
fn safe_mint_account_bytes() -> Vec<u8> {
    let mut bytes = vec![0u8; 82];
    // mint_authority: COption::None -> tag 0 already (bytes[0..4]).
    // supply (bytes[36..44]), little-endian.
    bytes[36..44].copy_from_slice(&1_000_000_000u64.to_le_bytes());
    bytes[44] = 6; // decimals
    bytes[45] = 1; // is_initialized = true
                   // freeze_authority: COption::None -> tag 0 already (bytes[46..50]).
    bytes
}

fn account_info_response(owner: &str, data_bytes: &[u8]) -> serde_json::Value {
    let data_b64 = base64::engine::general_purpose::STANDARD.encode(data_bytes);
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": 1},
            "value": {
                "data": [data_b64, "base64"],
                "executable": false,
                "lamports": 1_000_000,
                "owner": owner,
                "rentEpoch": 0,
            }
        }
    })
}

#[tokio::test]
async fn a_safe_candidate_opens_a_paper_position_then_exits_on_a_stop_loss() {
    let safe_mint = safe_mint();
    let rpc_server = MockServer::start().await;
    // Mint-authority check and the pump.fun on-chain read both call
    // getAccountInfo against the same mock host — a safe, 82-byte
    // legacy mint account answers both: the risk gate decodes real
    // authority flags from it, and the pump.fun reader just needs 81+
    // bytes to not error (its own decode of these particular bytes is
    // not meaningful, and is never gating).
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(account_info_response(
                risk::SPL_TOKEN_PROGRAM,
                &safe_mint_account_bytes(),
            )),
        )
        .mount(&rpc_server)
        .await;

    let dex_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/token-boosts/latest/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"tokenAddress": safe_mint, "chainId": "solana"}
        ])))
        .mount(&dex_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/token-profiles/latest/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
        .mount(&dex_server)
        .await;
    // First price read (at open time): $1.00.
    Mock::given(method("GET"))
        .and(path(format!("/latest/dex/tokens/{safe_mint}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "pairs": [{"priceUsd": "1.00", "liquidity": {"usd": 50_000.0}}]
        })))
        .up_to_n_times(1)
        .mount(&dex_server)
        .await;
    // Second price read (at mark time): $0.60 — below the default
    // policy's 0.7x stop multiple.
    Mock::given(method("GET"))
        .and(path(format!("/latest/dex/tokens/{safe_mint}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "pairs": [{"priceUsd": "0.60", "liquidity": {"usd": 50_000.0}}]
        })))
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
        max_open_positions: 6,
        position_size_usd: 20.0,
        // Deterministic for this test: the real default has a 5%
        // random failed-send rate (modeling Solana congestion/MEV),
        // which would otherwise make this test's "always fills, then
        // always stops out" assertion flaky.
        cost_model: CostModel {
            failed_tx_rate: 0.0,
            ..CostModel::conservative_default()
        },
        ..ShadowConfig::default()
    };
    let mut engine = ShadowEngine::new(config).unwrap();

    // One cycle: scan finds the candidate, clears the gate, opens the
    // paper position at the first price read ($1.00) — then the very
    // same cycle's own mark step re-prices it at the second price read
    // ($0.60), trips the default policy's 0.7x stop, and closes it.
    engine.run_once().await.unwrap();
    assert_eq!(
        engine.open_position_count(),
        0,
        "the position should have been opened then closed by the stop-loss within the one cycle"
    );

    let counts: std::collections::HashMap<String, u64> = engine
        .journal()
        .counts_by_kind()
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(*counts.get("open_paper").unwrap_or(&0), 1);
    assert_eq!(*counts.get("exit_paper").unwrap_or(&0), 1);
    assert!(*counts.get("heartbeat").unwrap_or(&0) >= 1);
}

#[tokio::test]
async fn a_risk_gate_rpc_failure_skips_the_candidate_fail_closed() {
    let safe_mint = safe_mint();
    let rpc_server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&rpc_server)
        .await;

    let dex_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/token-boosts/latest/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"tokenAddress": safe_mint, "chainId": "solana"}
        ])))
        .mount(&dex_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/token-profiles/latest/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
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

    assert_eq!(
        engine.open_position_count(),
        0,
        "a risk-gate RPC error must never open a position (fail closed)"
    );
    let counts: std::collections::HashMap<String, u64> = engine
        .journal()
        .counts_by_kind()
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(*counts.get("skip_safety").unwrap_or(&0), 1);
    assert_eq!(*counts.get("open_paper").unwrap_or(&0), 0);
}
