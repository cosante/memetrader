//! `launch`: official launchpad create/claim builders and launch fee
//! accounting. First pad: pump.fun.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-25-launch.md` and
//! `plans/ss-2026-11-15/file-tree/25-launch.md` for the full spec this
//! crate implements.
//!
//! **Per the owner's own standing rule** (`plans/memetrader.md`,
//! 2026-11-16: "Coin launch is still excluded for now", and this
//! session's own hard rule): nothing in this crate sends, broadcasts,
//! or actually launches a token — every public function here only
//! builds an *unsigned* [`ix::IxBundle`]/[`ClaimIx`] or returns a typed
//! refusal. No key, signer, or kill-switch dependency exists anywhere
//! in this crate.
//!
//! **Two documented deviations from FP-25's own spec, both logged in
//! `plans/memetrader.md`'s 2026-11-18 handoff note (the same
//! "`report`-not-built situation may recur" the prior `promote` crate
//! already hit):**
//!
//! 1. **No `monetization` workspace dependency.** FP-25's spec names
//!    `monetization` (FP-29) as a dependency, but FP-29's own spec
//!    names `launch` right back — a real two-crate cycle, not a
//!    transitive one. Per `storage`'s own doc comment ("the
//!    monetization ledger... every revenue/cost line this workspace
//!    produces gets one row here"), this crate writes its own expected
//!    creator-fee line directly via `storage::Store::append_ledger_row`
//!    (see [`record_expected_creator_fee`]) instead of depending on the
//!    aggregator crate that is supposed to consume it. `monetization`
//!    (built right after this crate, same session) reads the same
//!    `ledger` rows back out — no schema change, no second ledger.
//! 2. **`launchlab`/`dbc` never guess a byte layout.** Both pads'
//!    `create` are real, already-documented gaps in `ix` itself (see
//!    `ix::raydium`/`ix::meteora`'s own doc comments) — this crate
//!    mirrors that honesty with [`error::LaunchError::VenueUnsupported`]
//!    rather than inventing one. Only pump.fun (`pump.rs`) builds a
//!    real instruction today, directly on `ix::pump_create` (FP-13,
//!    already real and tested against a fetched IDL).

#![forbid(unsafe_code)]

pub mod cap;
pub mod claim;
pub mod compare;
pub mod dbc;
pub mod error;
pub mod launchlab;
pub mod manifest;
pub mod pump;

use chrono::Utc;
use types::UsdMicros;

pub use claim::{ClaimIx, ClaimRequest};
pub use error::{LaunchError, LaunchResult};
pub use manifest::{Allocation, Disclosure, FeeSchedule, LaunchManifest, PadKind, VestingSchedule};

/// Implemented by [`DefaultLauncher`]. Kept as a trait (not bare
/// functions) so a future MCP/CLI caller can hold `&dyn Launcher`
/// without naming a concrete storage backend, the same object-safety
/// convention `storage::Store`/`simulate::Simulator` already use.
pub trait Launcher {
    fn build_create(&self, manifest: &LaunchManifest) -> LaunchResult<ix::IxBundle>;
    fn build_claim(&self, request: &ClaimRequest) -> LaunchResult<ClaimIx>;
}

/// The one real implementation: dispatches by [`PadKind`], checks the
/// owner's launch cap before building a mainnet-shaped `create`, and
/// records an *expected* (never booked — no real send happened) ledger
/// line for the manifest's disclosed creator fee.
pub struct DefaultLauncher<'a> {
    store: &'a dyn storage::Store,
}

impl<'a> DefaultLauncher<'a> {
    pub fn new(store: &'a dyn storage::Store) -> Self {
        Self { store }
    }

    /// Checks `policy`'s owner-set daily launch cap before building
    /// anything. `launches_today` is caller-supplied (this crate does
    /// not itself count launches — that is the caller's own audit-log
    /// read, e.g. over `storage`'s `ledger`/`reports` rows).
    pub fn build_create_checked(
        &self,
        manifest: &LaunchManifest,
        policy: &dyn policy::PolicySnapshot,
        launches_today: u32,
    ) -> LaunchResult<ix::IxBundle> {
        cap::check_launch_cap(policy, launches_today)?;
        let bundle = self.build_create(manifest)?;
        record_expected_creator_fee(self.store, manifest)?;
        Ok(bundle)
    }
}

impl Launcher for DefaultLauncher<'_> {
    fn build_create(&self, manifest: &LaunchManifest) -> LaunchResult<ix::IxBundle> {
        match manifest.pad {
            PadKind::PumpFun => pump::build_create(manifest),
            PadKind::RaydiumLaunchLab => launchlab::build_create(manifest),
            PadKind::MeteoraDbc => dbc::build_create(manifest),
        }
    }

    fn build_claim(&self, request: &ClaimRequest) -> LaunchResult<ClaimIx> {
        claim::build_claim(request)
    }
}

/// See this crate's own top-level doc comment, deviation 1: writes the
/// `"creator_fees"` expected-revenue line `monetization` (FP-29) will
/// later read back out of the same `storage::LedgerRow` table, without
/// `launch` depending on `monetization` to do it.
pub fn record_expected_creator_fee(
    store: &dyn storage::Store,
    manifest: &LaunchManifest,
) -> LaunchResult<()> {
    // Expected fee is purely notional here (no live trade volume yet at
    // create time) — zero until real fills accrue; `monetization`'s own
    // `creator_fees` module is responsible for booking the real figure
    // once a claim actually lands. Recording the *line* now, at zero,
    // is what makes it visible in a daily report even before the first
    // real fee claim exists.
    let row = storage::LedgerRow::new_expected("creator_fees", UsdMicros(0));
    store.append_ledger_row(&row)?;
    tracing::info!(
        pad = manifest.pad.label(),
        mint = %manifest.mint,
        recorded_at = %Utc::now(),
        "launch: recorded expected creator_fees ledger line (paper/no real send)"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifest::test_support::valid_manifest;
    use policy::Policy;
    use std::path::PathBuf;
    use storage::Store;
    use tempfile::tempdir;

    fn policy_with_cap(max_launches_per_day: u32) -> Policy {
        let mut p = Policy {
            mode: types::Mode::Paper,
            kill_switch_path: PathBuf::from("/tmp/does-not-matter"),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        p.caps.max_launches_per_day = max_launches_per_day;
        p
    }

    #[test]
    fn default_launcher_dispatches_pump_fun_to_a_real_bundle() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("launch.redb")).unwrap();
        let launcher = DefaultLauncher::new(&db);
        let bundle = launcher.build_create(&valid_manifest()).unwrap();
        assert!(!bundle.instructions.is_empty());
    }

    #[test]
    fn build_create_checked_respects_the_zero_launch_cap() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("launch.redb")).unwrap();
        let launcher = DefaultLauncher::new(&db);
        let policy = policy_with_cap(0);
        let err = launcher
            .build_create_checked(&valid_manifest(), &policy, 0)
            .unwrap_err();
        assert!(matches!(err, LaunchError::CapExceeded { .. }));
    }

    #[test]
    fn build_create_checked_under_a_raised_cap_records_an_expected_ledger_row() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("launch.redb")).unwrap();
        let launcher = DefaultLauncher::new(&db);
        let policy = policy_with_cap(1);
        launcher
            .build_create_checked(&valid_manifest(), &policy, 0)
            .unwrap();
        let rows = db
            .ledger_rows_since(Utc::now() - chrono::Duration::minutes(1))
            .unwrap();
        assert!(rows.iter().any(|r| r.line == "creator_fees"));
    }
}
