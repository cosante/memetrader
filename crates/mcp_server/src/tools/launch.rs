//! `propose_launch`, `simulate_launch`, `execute_launch` — thin
//! wrappers over the already-real `launch` crate. This module adds no
//! new capability; it only adapts `launch::Launcher`'s API to this
//! server's tool-call shape.

use crate::error::McpResult;

/// `propose_launch`: builds the real (pump.fun-only, today)
/// `ix::IxBundle` via `launch::Launcher::build_create` — never checks
/// the owner's cap (that is `simulate_launch`/`execute_launch`'s job,
/// matching the propose/simulate/execute convention every other tool
/// group here uses).
pub fn propose_launch(
    launcher: &dyn launch::Launcher,
    manifest: &launch::LaunchManifest,
) -> McpResult<ix::IxBundle> {
    Ok(launcher.build_create(manifest)?)
}

/// `simulate_launch`: dry-checks the owner's launch cap without
/// building anything — tells the caller whether `execute_launch`
/// would even get past the cap gate.
pub fn simulate_launch(
    policy: &dyn policy::PolicySnapshot,
    launches_today: u32,
) -> types::SimulationOutcome {
    match launch::cap::check_launch_cap(policy, launches_today) {
        Ok(()) => types::SimulationOutcome {
            would_succeed: true,
            estimated_cost_usd_micros: 0,
            notes: vec!["launch cap currently permits one more launch today".to_string()],
        },
        Err(e) => types::SimulationOutcome {
            would_succeed: false,
            estimated_cost_usd_micros: 0,
            notes: vec![e.to_string()],
        },
    }
}

/// `execute_launch`: `launch::DefaultLauncher::build_create_checked`
/// already refuses a cap breach and records the expected ledger line —
/// this tool adds nothing beyond exposing that one call. The owner's
/// default cap (`max_launches_per_day = 0`) means this refuses by
/// default, as it should.
pub fn execute_launch(
    launcher: &launch::DefaultLauncher<'_>,
    manifest: &launch::LaunchManifest,
    policy: &dyn policy::PolicySnapshot,
    launches_today: u32,
) -> McpResult<ix::IxBundle> {
    Ok(launcher.build_create_checked(manifest, policy, launches_today)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use launch::manifest::{
        Allocation, Disclosure, FeeSchedule, LaunchManifest, PadKind, VestingSchedule,
    };

    fn valid_manifest() -> LaunchManifest {
        LaunchManifest {
            pad: PadKind::PumpFun,
            user: solana_pubkey::Pubkey::new_unique(),
            mint: solana_pubkey::Pubkey::new_unique(),
            creator: solana_pubkey::Pubkey::new_unique(),
            name: "Test Coin".to_string(),
            symbol: "TEST".to_string(),
            uri: "https://example.invalid/meta.json".to_string(),
            allocation: Allocation {
                team_bps: Some(500),
                public_bps: 9000,
                liquidity_bps: 500,
            },
            vesting: VestingSchedule::NONE,
            fees: FeeSchedule {
                creator_fee_bps: 100,
                platform_fee_bps: 100,
            },
            disclosure: Disclosure {
                not_an_investment: true,
                team_allocation_disclosed: true,
                public_disclosure_url: Some("https://example.invalid/disclosure".to_string()),
            },
            initial_buy_lamports: types::Lamports(0),
            fee_recipient: None,
            is_public: true,
        }
    }

    #[test]
    fn execute_launch_refuses_under_the_default_zero_cap() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("launch.redb")).unwrap();
        let launcher = launch::DefaultLauncher::new(&db);
        let manifest = valid_manifest();
        let policy = policy::Policy {
            mode: types::Mode::Paper,
            kill_switch_path: "/tmp/does-not-matter".into(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        assert!(execute_launch(&launcher, &manifest, &policy, 0).is_err());
        assert!(!simulate_launch(&policy, 0).would_succeed);
    }
}
