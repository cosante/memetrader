//! pump.fun official create (+ disclosed first buy), built directly on
//! top of `ix::pump_create` (FP-13, already real and tested against a
//! real fetched IDL). This module adds nothing to the on-chain byte
//! layout — it only maps a validated [`crate::manifest::LaunchManifest`]
//! onto `ix::pump_create::PumpCreateParams`.

use ix::pump_buy::PumpBuyParams;
use ix::pump_create::PumpCreateParams;
use ix::IxBundle;

use crate::error::{LaunchError, LaunchResult};
use crate::manifest::{LaunchManifest, ManifestValid, PadKind};

/// Builds the real pump.fun `create` instruction (plus a disclosed first
/// buy when `manifest.initial_buy_lamports` is nonzero). Validates the
/// manifest first — a manifest that failed disclosure never reaches
/// `ix`.
pub fn build_create(manifest: &LaunchManifest) -> LaunchResult<IxBundle> {
    debug_assert!(matches!(manifest.pad, PadKind::PumpFun));
    manifest.validate()?;

    let first_buy = if manifest.initial_buy_lamports.0 > 0 {
        let fee_recipient = manifest.fee_recipient.ok_or(LaunchError::ManifestInvalid {
            field: "fee_recipient",
            reason: "pump.fun's Global.fee_recipient is on-chain state this crate does \
                not fetch (that is rpc's job) — required when initial_buy_lamports is set"
                .to_string(),
        })?;
        Some(PumpBuyParams {
            user: manifest.user,
            mint: manifest.mint,
            fee_recipient,
            // `creator_vault`'s own PDA seed (added 2026-12-15 when
            // `ix::pump_buy`'s account list was brought in line with the
            // live, on-chain-fetched IDL — see that module's doc
            // comment): the same `creator` this `create` call itself set.
            creator: manifest.creator,
            // Honest limitation documented in `README.md`: this crate has
            // no live bonding-curve quote of its own (that is `rpc`/
            // `simulate`'s job, not `launch`'s) — `amount` is left at 0
            // ("accept whatever the curve gives"), `max_sol_cost` is the
            // owner's own disclosed initial-buy lamports, which already
            // caps the real spend regardless of the quoted amount.
            amount: 0,
            max_sol_cost: manifest.initial_buy_lamports.0,
        })
    } else {
        None
    };

    let params = PumpCreateParams {
        mint: manifest.mint,
        user: manifest.user,
        name: manifest.name.clone(),
        symbol: manifest.symbol.clone(),
        uri: manifest.uri.clone(),
        creator: manifest.creator,
        first_buy,
    };

    Ok(ix::pump_create::build(&params)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::test_support::valid_manifest;

    #[test]
    fn builds_a_real_create_bundle_for_a_valid_manifest() {
        let manifest = valid_manifest();
        let bundle = build_create(&manifest).unwrap();
        assert!(!bundle.instructions.is_empty());
        assert!(bundle.every_account_is_explained());
    }

    #[test]
    fn a_nonzero_initial_buy_appends_a_disclosed_second_instruction() {
        let mut manifest = valid_manifest();
        manifest.initial_buy_lamports = types::Lamports(1_000_000);
        let bundle = build_create(&manifest).unwrap();
        assert_eq!(bundle.instructions.len(), 2);
    }

    #[test]
    fn a_nonzero_initial_buy_without_a_fee_recipient_is_rejected() {
        let mut manifest = valid_manifest();
        manifest.initial_buy_lamports = types::Lamports(1_000_000);
        manifest.fee_recipient = None;
        assert!(build_create(&manifest).is_err());
    }

    #[test]
    fn an_invalid_manifest_is_rejected_before_touching_ix() {
        let mut manifest = valid_manifest();
        manifest.allocation.team_bps = None;
        assert!(build_create(&manifest).is_err());
    }
}
