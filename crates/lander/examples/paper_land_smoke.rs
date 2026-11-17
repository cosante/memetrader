//! Real, live smoke test of `DefaultLander::land` in `Mode::Paper`
//! against the real public Solana mainnet RPC
//! (`https://api.mainnet-beta.solana.com`) — no mock server, no key, no
//! real send. Run with:
//!
//! ```text
//! cargo run -p lander --example paper_land_smoke
//! ```
//!
//! This asks the real network for a real recent blockhash and runs a
//! real `simulateTransaction` call against a throwaway, unfunded
//! keypair's pubkey. The expected, honest outcome is
//! `LandOutcome::SimRejected` (the fee payer has no SOL to pay the
//! transaction fee) — that is the real network telling the truth about
//! a wallet with nothing in it, not a bug in this crate. The point of
//! this example is to prove the pipeline's kill/idempotency/policy/sim
//! stages, and its real JSON-RPC request/response handling, actually
//! work end to end against live infrastructure, never to pretend a
//! funded wallet exists.

use std::sync::Arc;

use kill::{FileKillSwitch, KillFilePath};
use lander::{pipeline::DefaultLander, LandRequest, Lander, RacePlan};
use rpc::{Endpoint, Pool, RpcKind};
use solana_sdk::pubkey::Pubkey;
use types::{IdempotencyKey, Mint, Mode, TokenProgramKind, Venue};

#[tokio::main]
async fn main() {
    let kill_path = std::env::temp_dir().join(format!(
        "memetrader-lander-paper-land-smoke-kill-{}",
        std::process::id()
    ));
    let kill_switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));

    let store_path = std::env::temp_dir().join(format!(
        "memetrader-lander-paper-land-smoke-store-{}",
        std::process::id()
    ));
    let store = storage::open(&store_path).expect("open a scratch store");

    let pool = Pool::new(vec![Endpoint::new(
        "mainnet-beta-public",
        "https://api.mainnet-beta.solana.com",
        None,
        RpcKind::PublicShared,
        0,
    )]);

    let lander = DefaultLander::new(
        Arc::new(kill_switch),
        policy::Caps::conservative_default(),
        lander::pipeline::paper_only_signer_socket_path(),
        Arc::new(pool),
        Arc::new(store),
        Some(types::AgentId::ClaudeCode),
    );

    let payer = Pubkey::new_unique();
    println!("throwaway (unfunded) payer: {payer}");

    let request = LandRequest {
        mode: Mode::Paper,
        idempotency_key: IdempotencyKey::new(format!(
            "paper-land-smoke-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ))
        .unwrap(),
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

    let result = lander
        .land(request)
        .await
        .expect("land() itself should not error");
    println!("outcome: {:?}", result.outcome);
    if let Some(sim) = &result.sim {
        println!(
            "sim: rpc_success={} would_send.allowed={} notes={:?}",
            sim.rpc_success, sim.would_send.allowed, sim.notes
        );
        if let Some(fail) = &sim.fail {
            println!("sim fail (expected for an unfunded throwaway payer): {fail:?}");
        }
    }

    let _ = std::fs::remove_file(&kill_path);
    let _ = std::fs::remove_file(&store_path);
}
