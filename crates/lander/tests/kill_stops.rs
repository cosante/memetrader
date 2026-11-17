//! A tripped kill switch refuses to land, before any sim/sign/send.

use std::path::PathBuf;
use std::sync::Arc;

use solana_sdk::pubkey::Pubkey;

use kill::{FileKillSwitch, KillFilePath, KillSource, KillSwitch, OwnerTrip};
use lander::{pipeline::DefaultLander, LandOutcome, LandRequest, Lander, RacePlan};
use rpc::{Endpoint, Pool, RpcKind};
use types::{IdempotencyKey, Mint, Mode, TokenProgramKind, Venue};

fn unique_temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-lander-kill-stops-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn minimal_request(mode: Mode) -> LandRequest {
    let payer = Pubkey::new_unique();
    LandRequest {
        mode,
        idempotency_key: IdempotencyKey::new("kill-stops-attempt-1").unwrap(),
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
        plan: RacePlan::default(),
    }
}

#[tokio::test]
async fn a_tripped_kill_switch_refuses_to_land() {
    let kill_path = unique_temp_path("kill-file");
    let switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));
    switch
        .trip(OwnerTrip(Some("test: refuse everything".to_string())).into_reason())
        .unwrap();

    let store_path = unique_temp_path("store");
    let store = storage::open(&store_path).unwrap();

    // An endpoint nothing listens on. If `DefaultLander::land` reached
    // sim or send before checking the kill switch, this test would
    // observe an `Err` (a connection failure), never a clean
    // `Ok(KillStopped)`.
    let pool = Pool::new(vec![Endpoint::new(
        "unreachable",
        "http://127.0.0.1:1",
        None,
        RpcKind::Local,
        0,
    )]);

    let lander = DefaultLander::new(
        Arc::new(switch),
        policy::Caps::conservative_default(),
        lander::pipeline::paper_only_signer_socket_path(),
        Arc::new(pool),
        Arc::new(store),
        None,
    );

    let result = lander.land(minimal_request(Mode::Live)).await.unwrap();
    assert!(matches!(result.outcome, LandOutcome::KillStopped { .. }));

    let _ = std::fs::remove_file(&kill_path);
    let _ = std::fs::remove_file(&store_path);
}
