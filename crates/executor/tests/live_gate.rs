//! The `~/.memetrader/LIVE` gate, proved at the wiremock/RPC level —
//! the same style of proof `crates/lander/tests/paper_does_not_send.rs`
//! and `crates/shadow/tests/no_send_capability.rs` already use for
//! their own paper-only paths: wire a **real** `lander::pipeline::
//! DefaultLander` to a mock RPC server with **zero** registered
//! routes, call through `LiveBackend::execute` with the sentinel file
//! absent, and assert the mock server received zero requests at all —
//! not just zero `sendTransaction` calls, zero calls of any kind
//! (no `getLatestBlockhash`, no `simulateTransaction`), since the gate
//! sits before `tx_builder`/`lander` are touched at all.

use std::path::PathBuf;
use std::sync::Arc;

use solana_pubkey::Pubkey;
use wiremock::MockServer;

use executor::live_backend::TxBuilder;
use executor::{
    Executor, ExecutorError, ExecutorResult, LiveBackend, LiveSentinelPath, OrderIntent,
};
use kill::{FileKillSwitch, KillFilePath};
use lander::pipeline::{paper_only_signer_socket_path, DefaultLander};
use rpc::{Endpoint, Pool, RpcKind};
use simulate::FeePlan;
use types::{
    AgentId, Explanation, Lamports, Mint, Mode, Side, TokenProgramKind, TradeIntent, Venue,
};

fn unique_temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-executor-live-gate-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

struct PanicsIfCalledTxBuilder;
impl TxBuilder for PanicsIfCalledTxBuilder {
    fn build(&self, _intent: &OrderIntent) -> ExecutorResult<ix::compose::BuiltTx> {
        panic!("tx_builder.build must never be called while the LIVE sentinel is absent");
    }
}

fn sample_trade() -> TradeIntent {
    TradeIntent {
        id: types::IntentId::new(),
        agent: AgentId::ClaudeCode,
        mode: Mode::Live,
        venue: Venue::Pump,
        mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
        side: Side::Buy,
        amount_lamports: Lamports::from_sol(0.05).unwrap(),
        max_slippage_bps: 150,
        reason: Explanation::new("live gate test"),
    }
}

#[tokio::test]
async fn with_the_sentinel_absent_the_real_lander_pipeline_never_sees_a_single_rpc_request() {
    // Zero registered mocks: any request at all (even a 404-shaped
    // one) would still show up in `received_requests()` below.
    let rpc_server = MockServer::start().await;

    let kill_path = unique_temp_path("kill-file");
    let kill_switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));
    let store_path = unique_temp_path("store");
    let store = storage::open(&store_path).unwrap();
    let pool = Pool::new(vec![Endpoint::new(
        "mock",
        rpc_server.uri(),
        None,
        RpcKind::Local,
        0,
    )]);

    let real_lander = Arc::new(DefaultLander::new(
        Arc::new(kill_switch),
        policy::Caps::conservative_default(),
        paper_only_signer_socket_path(),
        Arc::new(pool),
        Arc::new(store),
        None,
    ));

    let sentinel = LiveSentinelPath::new(unique_temp_path("LIVE-absent"));
    assert!(!sentinel.exists());

    let backend = LiveBackend::new(
        sentinel.clone(),
        real_lander,
        Arc::new(PanicsIfCalledTxBuilder),
        "default",
        FeePlan::none(),
        lander::RacePlan {
            rpc_race: true,
            jito: None,
        },
    );

    let err = backend
        .execute(&sample_trade(), test_ctx())
        .await
        .unwrap_err();
    assert!(matches!(err, ExecutorError::LiveDisabled(path) if path == sentinel.path()));

    let requests = rpc_server.received_requests().await.unwrap();
    assert!(
        requests.is_empty(),
        "expected zero RPC requests with the LIVE sentinel absent, saw {}",
        requests.len()
    );

    let _ = std::fs::remove_file(&kill_path);
    let _ = std::fs::remove_file(&store_path);
}

fn test_ctx() -> executor::ExecutionContext {
    executor::ExecutionContext {
        mint_price_usd: 0.0,
        sol_usd_price: 0.0,
        now: chrono::Utc::now(),
    }
}
