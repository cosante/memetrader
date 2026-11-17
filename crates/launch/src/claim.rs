//! Official fee-claim builders. **Honest gap, not a guessed
//! instruction:** as of this crate landing, `ix` has no independently-
//! verified on-chain "claim creator fees" instruction layout for any
//! pad (pump.fun/PumpSwap's `ix` modules only cover create/buy/sell;
//! LaunchLab/DBC's own `create` is already a documented gap in
//! `launchlab.rs`/`dbc.rs`). [`build_claim`] still does real work —
//! typed request validation and a named, specific refusal — it simply
//! cannot hand back a real instruction until a future `ix` task adds a
//! verified claim builder (`launchlab::fee_key_change` already flags
//! exactly what that future builder needs to account for on that pad).

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::error::{LaunchError, LaunchResult};
use crate::manifest::PadKind;

/// A request to claim accrued creator fees for one mint on one pad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRequest {
    pub pad: PadKind,
    #[serde(with = "pubkey_as_string")]
    pub mint: Pubkey,
    #[serde(with = "pubkey_as_string")]
    pub claimant: Pubkey,
}

mod pubkey_as_string {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(value: &Pubkey, serializer: S) -> Result<S::Ok, S::Error> {
        value.to_string().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Pubkey, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Pubkey::from_str(&raw).map_err(serde::de::Error::custom)
    }
}

/// Wraps whatever a future verified `ix` claim builder would return.
/// Kept as its own type (per FP-25's "Key types": `ClaimIx`) rather
/// than reusing `ix::IxBundle` directly, so a caller holding a
/// `ClaimIx` always knows it came through this crate's own
/// request-validation path first.
#[derive(Debug, Clone)]
pub struct ClaimIx {
    pub pad: PadKind,
    pub bundle: ix::IxBundle,
}

/// Validates `request`, then always returns
/// [`LaunchError::VenueUnsupported`] today — see this module's own doc
/// comment for why, and `README.md` for the re-check recipe once `ix`
/// adds a real claim builder for any pad.
pub fn build_claim(request: &ClaimRequest) -> LaunchResult<ClaimIx> {
    if request.mint == Pubkey::default() {
        return Err(LaunchError::ManifestInvalid {
            field: "mint",
            reason: "must not be the default/all-zero pubkey".to_string(),
        });
    }
    Err(LaunchError::VenueUnsupported {
        pad: request.pad.label(),
        operation: "claim",
        reason: "no pad in this workspace has an independently-verified on-chain \
            fee-claim instruction layout yet — see ix's own create/buy/sell-only \
            module list",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(pad: PadKind) -> ClaimRequest {
        ClaimRequest {
            pad,
            mint: Pubkey::new_unique(),
            claimant: Pubkey::new_unique(),
        }
    }

    #[test]
    fn claim_is_honestly_unsupported_for_every_pad() {
        for pad in [
            PadKind::PumpFun,
            PadKind::RaydiumLaunchLab,
            PadKind::MeteoraDbc,
        ] {
            let err = build_claim(&request(pad)).unwrap_err();
            assert!(matches!(
                err,
                LaunchError::VenueUnsupported {
                    operation: "claim",
                    ..
                }
            ));
        }
    }

    #[test]
    fn a_default_mint_is_rejected_before_the_venue_check() {
        let mut r = request(PadKind::PumpFun);
        r.mint = Pubkey::default();
        let err = build_claim(&r).unwrap_err();
        assert!(matches!(
            err,
            LaunchError::ManifestInvalid { field: "mint", .. }
        ));
    }
}
