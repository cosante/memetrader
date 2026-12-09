//! Standalone binary: runs `risk::rugcheck_gate::check`,
//! `risk::serial_launch_gate::check`, and `risk::socials_gate::check`
//! for real, live, against real pump.fun mints — the Long Tail
//! hackathon Trading-track proof that these three gates (the ones
//! `README.md` used to describe as "not yet reimplemented as live
//! gates in this Rust workspace") actually call RugCheck, DexScreener,
//! and live Solana RPC, not a fixture.
//!
//! ```sh
//! cargo run -p risk --bin safety-gates-check
//! cargo run -p risk --bin safety-gates-check -- <mint1> <mint2> ...
//! ```
//!
//! With no argument, checks real pump.fun mint addresses pulled
//! straight from the owner's real TypeScript production bot's own
//! append-only log (`~/.padre-bot/bot.log`) — real candidates that bot
//! actually scanned in production, not hand-picked fixtures.

use risk::{rugcheck_gate, serial_launch_gate, socials_gate, RiskFlag};
use rpc::{Endpoint, Pool, RpcKind};
use serde::Serialize;
use solana_sdk::pubkey::Pubkey;
use std::str::FromStr;

#[derive(Debug, Serialize)]
struct MintResult {
    mint: String,
    rugcheck_looked_up: bool,
    rugcheck_creator: Option<String>,
    rugcheck_score_normalised: Option<f64>,
    rugcheck_flags: Vec<String>,
    socials_finding: Option<String>,
    socials_flags: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SerialLaunchResult {
    creator: String,
    looked_up: bool,
    launches_in_window: Option<u16>,
    total_curves: Option<usize>,
    migrated_curves: Option<usize>,
    flags: Vec<String>,
}

fn flag_names(flags: &[RiskFlag]) -> Vec<String> {
    flags.iter().map(|f| format!("{f:?}")).collect()
}

fn public_rpc_pool() -> Pool {
    Pool::new(vec![Endpoint::new(
        "public-mainnet-beta",
        "https://api.mainnet-beta.solana.com",
        None,
        RpcKind::PublicShared,
        0,
    )])
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Real pump.fun mints the owner's own live production bot
    // (`~/.padre-bot/bot.mjs`) actually scanned, pulled straight from
    // its own append-only `bot.log` — never hand-picked fixtures.
    let mints = if args.is_empty() {
        vec![
            "HAHLQoLjYE8CPm7XipSXij425q77SFBWgu6GQhPGpump".to_string(),
            "DunRxusqQj6xrqyaTEQ55hPVNPxpzYVobpGU5JFYpump".to_string(),
            "HLXa8TgMpY2Q3FCHDRHuYteAgF12H2aeSeweSr72pump".to_string(),
        ]
    } else {
        args
    };

    let rugcheck_client = rugcheck_gate::RugCheckClient::new();
    let socials_client = socials_gate::DexScreenerSocialsClient::new();

    let mut mint_results = Vec::with_capacity(mints.len());
    let mut first_real_creator: Option<Pubkey> = None;

    for mint in &mints {
        let (rc_summary, rc_flags) = rugcheck_gate::check(&rugcheck_client, mint).await;
        let (soc_finding, soc_flags) = socials_gate::check(&socials_client, mint).await;

        if first_real_creator.is_none() {
            if let Some(creator_str) = rc_summary.as_ref().and_then(|s| s.creator.as_deref()) {
                if let Ok(pk) = Pubkey::from_str(creator_str) {
                    first_real_creator = Some(pk);
                }
            }
        }

        eprintln!(
            "{mint}: rugcheck_looked_up={} rugcheck_flags={:?} socials={:?}",
            rc_summary.is_some(),
            flag_names(&rc_flags),
            soc_finding
        );

        mint_results.push(MintResult {
            mint: mint.clone(),
            rugcheck_looked_up: rc_summary.is_some(),
            rugcheck_creator: rc_summary.as_ref().and_then(|s| s.creator.clone()),
            rugcheck_score_normalised: rc_summary.as_ref().map(|s| s.score_normalised),
            rugcheck_flags: flag_names(&rc_flags),
            socials_finding: soc_finding.map(|f| format!("{f:?}")),
            socials_flags: flag_names(&soc_flags),
        });
    }

    let serial_launch_result = match first_real_creator {
        Some(creator) => {
            eprintln!("serial-launch-gate: checking real creator wallet {creator} on-chain");
            let pool = public_rpc_pool();
            let cfg = serial_launch_gate::SerialLaunchConfig::default();
            let (summary, flags) = serial_launch_gate::check(&pool, &creator, &cfg).await;
            eprintln!(
                "serial-launch-gate: looked_up={} summary={summary:?} flags={:?}",
                summary.is_some(),
                flag_names(&flags)
            );
            SerialLaunchResult {
                creator: creator.to_string(),
                looked_up: summary.is_some(),
                launches_in_window: summary.map(|s| s.launches_in_window),
                total_curves: summary.map(|s| s.total_curves),
                migrated_curves: summary.map(|s| s.migrated_curves),
                flags: flag_names(&flags),
            }
        }
        None => {
            eprintln!(
                "serial-launch-gate: no real creator wallet resolved from any of the mints above \
                 (RugCheck may have no report for them anymore) — skipped"
            );
            SerialLaunchResult {
                creator: String::new(),
                looked_up: false,
                launches_in_window: None,
                total_curves: None,
                migrated_curves: None,
                flags: Vec::new(),
            }
        }
    };

    #[derive(Serialize)]
    struct Output {
        mints: Vec<MintResult>,
        serial_launch: SerialLaunchResult,
    }
    let output = Output {
        mints: mint_results,
        serial_launch: serial_launch_result,
    };

    let out_dir = "data/risk-safety-gates";
    std::fs::create_dir_all(out_dir)?;
    let out_path = format!(
        "{out_dir}/run-{}.json",
        chrono::Utc::now().format("%Y%m%dT%H%M%SZ")
    );
    std::fs::write(&out_path, serde_json::to_string_pretty(&output)?)?;
    eprintln!("wrote {out_path}");

    Ok(())
}
