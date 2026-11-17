//! Meteora DBC (Dynamic Bonding Curve) official create. **A real,
//! documented gap:** `ix::meteora`'s own doc comment states DBC/DAMM
//! swap and create are not independently verified (only DLMM's legacy
//! `swap` is) — this module refuses the same way `launchlab::build_create`
//! does, never with a guessed byte layout.

use crate::error::{LaunchError, LaunchResult};
use crate::manifest::LaunchManifest;

/// Always [`LaunchError::VenueUnsupported`] today — see this module's
/// own doc comment and `ix::meteora`'s.
pub fn build_create(manifest: &LaunchManifest) -> LaunchResult<ix::IxBundle> {
    debug_assert!(matches!(manifest.pad, crate::manifest::PadKind::MeteoraDbc));
    Err(LaunchError::VenueUnsupported {
        pad: "meteora_dbc",
        operation: "create",
        reason: "ix::meteora only independently verified DLMM's legacy swap; \
            DBC/DAMM swap and create are a documented gap there too",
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
        manifest.pad = PadKind::MeteoraDbc;
        let err = build_create(&manifest).unwrap_err();
        assert!(matches!(
            err,
            LaunchError::VenueUnsupported {
                pad: "meteora_dbc",
                operation: "create",
                ..
            }
        ));
    }
}
