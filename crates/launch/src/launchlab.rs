//! Raydium LaunchLab official create. **A real, documented gap, not a
//! guessed byte layout:** `ix::raydium`'s own doc comment already
//! states LaunchLab's `create`/`initialize` instruction was not
//! independently verified to the same confidence as its `buy`/`sell`
//! (it needs a curve/platform-config surface that task did not fetch).
//! This module honestly refuses to build one rather than guess — the
//! same `VenueUnsupported` convention `ix::error::IxError` and
//! `decode::DecodeError::UnsupportedVariant` already established.
//!
//! **The fee-key change, surfaced (per FP-25's own goal):** LaunchLab
//! migrated its fee-claim authority from a per-pool PDA to a single
//! global `platform_config` account sometime after its initial launch
//! (per `@raydium-io/raydium-sdk-v2`'s own changelog, referenced in
//! `ix::raydium`'s doc comment) — [`FeeKeyChange`] records that fact so
//! a caller building a manifest against this pad is warned up front,
//! instead of only discovering it the day a stale fee-claim key stops
//! working.

use crate::error::{LaunchError, LaunchResult};
use crate::manifest::LaunchManifest;

/// What changed, and when, about how LaunchLab pays out creator fees.
/// Not executable — this is a disclosure the caller should surface to
/// the owner before relying on any cached fee-claim key for this pad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeeKeyChange {
    pub pad: &'static str,
    pub summary: &'static str,
}

/// The one LaunchLab-specific fact this module knows for certain,
/// independent of whether `create` itself can be built yet.
pub fn fee_key_change() -> FeeKeyChange {
    FeeKeyChange {
        pad: "raydium_launchlab",
        summary: "LaunchLab moved creator-fee-claim authority from a \
            per-pool PDA to a single global `platform_config` account \
            — re-derive the claim key from `platform_config`, never \
            reuse a cached per-pool key.",
    }
}

/// Always [`LaunchError::VenueUnsupported`] today — see this module's
/// own doc comment. Still real code, not `todo!()`: it validates the
/// manifest's pad field matches this module before refusing, and the
/// refusal carries the exact, named reason a caller/owner needs.
pub fn build_create(manifest: &LaunchManifest) -> LaunchResult<ix::IxBundle> {
    debug_assert!(matches!(
        manifest.pad,
        crate::manifest::PadKind::RaydiumLaunchLab
    ));
    Err(LaunchError::VenueUnsupported {
        pad: "raydium_launchlab",
        operation: "create",
        reason: "ix::raydium's LaunchLab create/initialize layout is not yet \
            independently verified against a real platform_config fetch — \
            see ix::raydium's own doc comment",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::test_support::valid_manifest;
    use crate::manifest::PadKind;

    #[test]
    fn create_is_honestly_unsupported_not_guessed() {
        let mut manifest = valid_manifest();
        manifest.pad = PadKind::RaydiumLaunchLab;
        let err = build_create(&manifest).unwrap_err();
        assert!(matches!(
            err,
            LaunchError::VenueUnsupported {
                pad: "raydium_launchlab",
                operation: "create",
                ..
            }
        ));
    }

    #[test]
    fn fee_key_change_names_the_real_migration() {
        let change = fee_key_change();
        assert_eq!(change.pad, "raydium_launchlab");
        assert!(change.summary.contains("platform_config"));
    }
}
