//! `Mode::Paper` writes an audit row (via `storage`), but never makes a
//! send-shaped network call — simulation still runs for real against a
//! mock RPC endpoint, so this test also proves the pipeline reaches
//! sim in paper mode, not just that it stops short of sending.

use std::path::PathBuf;
use std::sync::Arc;

use solana_sdk::pubkey::Pubkey;
use wiremock::matchers::{body_partial_json, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

use kill::{FileKillSwitch, KillFilePath};
use lander::{pipeline::DefaultLander, LandOutcome, LandRequest, Lander, RacePlan};
use rpc::{Endpoint, Pool, RpcKind};
use types::{IdempotencyKey, Mint, Mode, TokenProgramKind, Venue};

fn unique_temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-lander-paper-does-not-send-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[tokio::test]
async fn paper_mode_runs_sim_but_never_sends() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(body_partial_json(serde_json::json!({ "method": "getLatestBlockhash" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "context": { "slot": 1 }, "value": { "blockhash": "11111111111111111111111111111111" } },
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(body_partial_json(serde_json::json!({ "method": "simulateTransaction" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "context": { "slot": 1 },
                "value": { "err": null, "logs": ["Program 11111111111111111111111111111111 success"], "unitsConsumed": 150 },
            },
        })))
        .mount(&server)
        .await;

    let kill_path = unique_temp_path("kill-file");
    let kill_switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));

    let store_path = unique_temp_path("store");
    let store = storage::open(&store_path).unwrap();

    let pool = Pool::new(vec![Endpoint::new(
        "mock",
        server.uri(),
        None,
        RpcKind::Local,
        0,
    )]);

    let lander = DefaultLander::new(
        Arc::new(kill_switch),
        policy::Caps::conservative_default(),
        lander::pipeline::paper_only_signer_socket_path(),
        Arc::new(pool),
        Arc::new(store),
        None,
    );

    let payer = Pubkey::new_unique();
    let request = LandRequest {
        mode: Mode::Paper,
        idempotency_key: IdempotencyKey::new("paper-attempt-1").unwrap(),
        key_id: "default".to_string(),
        built_tx: ix::compose::BuiltTx {
            payer,
            instructions: vec![],
            accounts_explained: vec![],
        },
        venue: Venue::Other,
        mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
        spend_lamports: None,
        expected_amount: 0,
        max_slippage_bps: 100,
        fees: simulate::FeePlan::none(),
        honeypot_probe: None,
        plan: RacePlan {
            rpc_race: true,
            jito: None,
        },
    };

    let result = lander.land(request).await.unwrap();
    assert!(matches!(result.outcome, LandOutcome::DryRun { .. }));
    assert!(
        result.sim.is_some(),
        "paper mode should still run a real simulation"
    );
    assert!(result.sim.unwrap().rpc_success);

    // Never a sendTransaction call, even though `plan.rpc_race` was
    // requested — `Mode::Paper` short-circuits before `pipeline::run`
    // ever asks `signer` for a signature.
    let requests = server.received_requests().await.unwrap();
    for req in &requests {
        let body = String::from_utf8_lossy(&req.body);
        assert!(
            !body.contains("sendTransaction"),
            "paper mode must never call sendTransaction, saw: {body}"
        );
    }

    let _ = std::fs::remove_file(&kill_path);
    let _ = std::fs::remove_file(&store_path);
}
