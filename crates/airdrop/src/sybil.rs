//! Hard-fail if a campaign asks for multi-wallet rings. Two distinct
//! checks, both refusals rather than warnings:
//! - [`reject_ring_campaign`]: the campaign itself (per
//!   [`crate::allowlist::Campaign::requires_multiple_wallets`]) is a
//!   multi-wallet points program — refused before any plan is even
//!   looked at.
//! - [`reject_ring_plan`]: a *proposed plan* names more than one
//!   distinct [`crate::actions::WalletRef`] — refused even if the
//!   campaign itself was not flagged (an agent could still try to
//!   build a ring-shaped plan for an otherwise-fine campaign).

use std::collections::HashSet;

use crate::actions::FarmAction;
use crate::allowlist::Campaign;
use crate::error::{FarmError, FarmResult};

pub fn reject_ring_campaign(campaign: &Campaign) -> FarmResult<()> {
    if campaign.requires_multiple_wallets {
        Err(FarmError::RefusedSybil(campaign.name.clone()))
    } else {
        Ok(())
    }
}

pub fn reject_ring_plan(campaign: &Campaign, actions: &[FarmAction]) -> FarmResult<()> {
    let distinct_wallets: HashSet<&crate::actions::WalletRef> =
        actions.iter().map(FarmAction::wallet).collect();
    if distinct_wallets.len() > 1 {
        Err(FarmError::RefusedSybil(campaign.name.clone()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::WalletRef;
    use solana_sdk::pubkey::Pubkey;

    fn campaign(requires_multiple_wallets: bool) -> Campaign {
        Campaign {
            id: crate::allowlist::CampaignId::new(),
            name: "test campaign".to_string(),
            requires_multiple_wallets,
            notes: None,
        }
    }

    fn fixture_action(wallet: &str) -> FarmAction {
        FarmAction::Swap {
            wallet: WalletRef(wallet.to_string()),
            venue: types::Venue::Jupiter,
            mint: types::Mint::legacy(Pubkey::new_unique()),
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(1_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        }
    }

    #[test]
    fn a_ring_campaign_is_refused_outright() {
        let campaign = campaign(true);
        assert!(matches!(
            reject_ring_campaign(&campaign),
            Err(FarmError::RefusedSybil(_))
        ));
    }

    #[test]
    fn a_non_ring_campaign_passes() {
        let campaign = campaign(false);
        assert!(reject_ring_campaign(&campaign).is_ok());
    }

    #[test]
    fn a_plan_naming_two_wallets_is_refused_even_for_a_clean_campaign() {
        let campaign = campaign(false);
        let actions = vec![fixture_action("wallet-a"), fixture_action("wallet-b")];
        assert!(matches!(
            reject_ring_plan(&campaign, &actions),
            Err(FarmError::RefusedSybil(_))
        ));
    }

    #[test]
    fn a_plan_naming_one_wallet_repeatedly_passes() {
        let campaign = campaign(false);
        let actions = vec![fixture_action("wallet-a"), fixture_action("wallet-a")];
        assert!(reject_ring_plan(&campaign, &actions).is_ok());
    }
}
