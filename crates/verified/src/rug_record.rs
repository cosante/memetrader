//! Past-mint rug record for a builder wallet. Reuses, rather than
//! duplicates, this workspace's own live safety gates
//! (`risk::rugcheck_gate`, `risk::serial_launch_gate`) — the exact
//! functions `crates/risk/src/bin/safety_gates_check.rs` already
//! proved live against real pump.fun mints (HACK-7 continued,
//! 2026-12-09).
//!
//! RugCheck's API is mint-keyed, not wallet-keyed, and this workspace
//! has no wallet->mints reverse index yet (the serial-launch gate
//! counts a creator's bonding curves but does not decode each curve's
//! own mint field) — so callers that already know a wallet's past
//! mints (e.g. from this project's own saved run data, or a future
//! indexer) pass them in via `known_mints`. Never guesses: a wallet
//! with no `known_mints` simply gets `rug_checked_mints: vec![]`
//! alongside its real on-chain launch-activity count.

use risk::{rugcheck_gate, serial_launch_gate, RiskFlag};
use rpc::{Endpoint, Pool, RpcKind};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MintRugCheck {
    pub mint: String,
    pub looked_up: bool,
    pub score_normalised: Option<f64>,
    pub rugged: Option<bool>,
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MintRugRecord {
    pub wallet: String,
    pub rug_checked_mints: Vec<MintRugCheck>,
    /// Real on-chain pump.fun bonding-curve count for this creator
    /// wallet (`serial_launch_gate`'s own `total_curves`) — "how many
    /// coins has this wallet actually created", independent of whether
    /// any specific mint was passed in via `known_mints`.
    pub total_pump_fun_curves: Option<usize>,
    pub launches_in_last_24h: Option<u16>,
    pub serial_launch_flags: Vec<String>,
}

fn flag_names(flags: &[RiskFlag]) -> Vec<String> {
    flags.iter().map(|f| format!("{f:?}")).collect()
}

/// A plain public mainnet-beta RPC pool — the same construction
/// `crates/risk/src/bin/safety_gates_check.rs` uses for the live
/// serial-launch gate (pump.fun bonding curves only exist on mainnet).
pub fn public_mainnet_pool() -> Pool {
    pool_for("https://api.mainnet-beta.solana.com")
}

/// A mainnet pool on one URL or a comma-separated list, tried in order
/// (e.g. a history-serving RPC first, mainnet-beta for program scans).
pub fn pool_for(urls: &str) -> Pool {
    Pool::new(
        urls.split(',')
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .enumerate()
            .map(|(i, u)| Endpoint::new(format!("mainnet-{i}"), u, None, RpcKind::PublicShared, i as u32))
            .collect(),
    )
}


pub async fn check(wallet: &Pubkey, known_mints: &[String]) -> MintRugRecord {
    let rugcheck_client = rugcheck_gate::RugCheckClient::new();
    let mut rug_checked_mints = Vec::with_capacity(known_mints.len());
    for mint in known_mints {
        let (summary, flags) = rugcheck_gate::check(&rugcheck_client, mint).await;
        rug_checked_mints.push(MintRugCheck {
            mint: mint.clone(),
            looked_up: summary.is_some(),
            score_normalised: summary.as_ref().map(|s| s.score_normalised),
            rugged: summary.as_ref().map(|s| s.rugged),
            flags: flag_names(&flags),
        });
    }

    let pool = public_mainnet_pool();
    let cfg = serial_launch_gate::SerialLaunchConfig::default();
    let (serial_summary, serial_flags) = serial_launch_gate::check(&pool, wallet, &cfg).await;

    MintRugRecord {
        wallet: wallet.to_string(),
        rug_checked_mints,
        total_pump_fun_curves: serial_summary.map(|s| s.total_curves),
        launches_in_last_24h: serial_summary.map(|s| s.launches_in_window),
        serial_launch_flags: flag_names(&serial_flags),
    }
}
