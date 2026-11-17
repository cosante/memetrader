//! `airdrop`: allowlisted airdrop and points campaigns under policy.
//! Only owner-allowlisted campaigns run — [`OwnerAllowlistedRunner`]
//! refuses anything not in [`allowlist::Campaign`]'s own owner-edited
//! list (`allowlist.rs`'s module doc comment explains why that list
//! lives in this crate's own `CAMPAIGNS.toml`, not `policy::Policy`).
//! A wash (self-trade) plan and a multi-wallet (Sybil) campaign or plan
//! are both hard-refused, never just logged — see `actions.rs` and
//! `sybil.rs`.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-31-airdrop.md` and
//! `plans/ss-2026-11-15/file-tree/31-airdrop.md` for the full spec
//! this crate implements.
//!
//! **This crate never sends anything.** `CampaignRunner::validate_plan`
//! only ever checks a proposed `Vec<FarmAction>` and returns `Ok(())`
//! or refuses it — handing an approved plan to `lander`/`ix` for real
//! execution is a future caller's job, not this crate's. It never
//! reads or logs a key, never clears the kill switch, and never
//! exposes an MCP tool that raises a cap.

#![forbid(unsafe_code)]

pub mod actions;
pub mod allowlist;
mod error;
pub mod sybil;

pub use actions::{contains_wash_pattern, FarmAction, WalletRef};
pub use allowlist::{Campaign, CampaignId, CampaignSource};
pub use error::{FarmError, FarmResult};

/// Allowlisted airdrop/points-campaign runner: loads the owner's
/// campaign list once at construction, then only ever validates
/// (never executes) a proposed plan against it.
pub trait CampaignRunner {
    /// Every campaign the owner has allowlisted, in load order. A
    /// campaign that itself `requires_multiple_wallets` is still
    /// listed here (so a reader can see it exists and why it is
    /// refused) — [`CampaignRunner::validate_plan`] is what actually
    /// refuses running it.
    fn allowed_campaigns(&self) -> &[Campaign];

    fn campaign(&self, id: CampaignId) -> Option<&Campaign>;

    /// Refuses outright (never silently drops an action and
    /// continues) if:
    /// - `id` is not on the allowlist ([`FarmError::UnknownCampaign`]),
    /// - the campaign requires multiple wallets
    ///   ([`FarmError::RefusedSybil`], via `sybil::reject_ring_campaign`),
    /// - the proposed plan itself names more than one distinct wallet
    ///   ([`FarmError::RefusedSybil`], via `sybil::reject_ring_plan`),
    /// - the plan contains a self-trade/wash pattern
    ///   ([`FarmError::RefusedWash`], via `actions::contains_wash_pattern`),
    /// - the plan is empty ([`FarmError::EmptyPlan`]), or
    /// - any action in it names a program this workspace has no real
    ///   organic execution path for
    ///   ([`FarmAction::uses_organic_program`]).
    fn validate_plan(&self, id: CampaignId, actions: &[FarmAction]) -> FarmResult<()> {
        let campaign = self.campaign(id).ok_or(FarmError::UnknownCampaign(id))?;

        sybil::reject_ring_campaign(campaign)?;

        if actions.is_empty() {
            return Err(FarmError::EmptyPlan);
        }

        sybil::reject_ring_plan(campaign, actions)?;

        if contains_wash_pattern(actions) {
            return Err(FarmError::RefusedWash(campaign.name.clone()));
        }

        for action in actions {
            if !action.uses_organic_program() {
                return Err(FarmError::RefusedWash(format!(
                    "{}: program {} is not a known organic execution path",
                    campaign.name,
                    action.program_id()
                )));
            }
        }

        Ok(())
    }
}

/// The one real [`CampaignRunner`]: an in-memory list loaded once from
/// an [`allowlist::CampaignSource`].
pub struct OwnerAllowlistedRunner {
    campaigns: Vec<Campaign>,
}

impl OwnerAllowlistedRunner {
    pub fn load(source: &dyn CampaignSource) -> FarmResult<Self> {
        Ok(Self {
            campaigns: source.load()?,
        })
    }

    pub fn from_campaigns(campaigns: Vec<Campaign>) -> Self {
        Self { campaigns }
    }
}

impl CampaignRunner for OwnerAllowlistedRunner {
    fn allowed_campaigns(&self) -> &[Campaign] {
        &self.campaigns
    }

    fn campaign(&self, id: CampaignId) -> Option<&Campaign> {
        self.campaigns.iter().find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;

    fn fixture_action(wallet: &str, side: types::Side) -> FarmAction {
        FarmAction::Swap {
            wallet: WalletRef(wallet.to_string()),
            venue: types::Venue::Jupiter,
            mint: types::Mint::legacy(Pubkey::new_unique()),
            side,
            notional_usd: types::UsdMicros(1_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        }
    }

    #[test]
    fn unknown_campaign_id_is_refused() {
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![]);
        let result =
            runner.validate_plan(CampaignId::new(), &[fixture_action("w", types::Side::Buy)]);
        assert!(matches!(result, Err(FarmError::UnknownCampaign(_))));
    }

    #[test]
    fn a_clean_single_wallet_plan_on_an_allowlisted_campaign_validates() {
        let campaign = Campaign::new("jupiter points").unwrap();
        let id = campaign.id;
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);
        let plan = vec![fixture_action("owner-wallet", types::Side::Buy)];
        assert!(runner.validate_plan(id, &plan).is_ok());
    }

    #[test]
    fn a_ring_campaign_refuses_even_a_clean_plan() {
        let mut campaign = Campaign::new("shady ring").unwrap();
        campaign.requires_multiple_wallets = true;
        let id = campaign.id;
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);
        let plan = vec![fixture_action("owner-wallet", types::Side::Buy)];
        assert!(matches!(
            runner.validate_plan(id, &plan),
            Err(FarmError::RefusedSybil(_))
        ));
    }

    #[test]
    fn a_multi_wallet_plan_is_refused_even_on_a_clean_campaign() {
        let campaign = Campaign::new("jupiter points").unwrap();
        let id = campaign.id;
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);
        let plan = vec![
            fixture_action("wallet-a", types::Side::Buy),
            fixture_action("wallet-b", types::Side::Buy),
        ];
        assert!(matches!(
            runner.validate_plan(id, &plan),
            Err(FarmError::RefusedSybil(_))
        ));
    }

    #[test]
    fn an_empty_plan_is_refused() {
        let campaign = Campaign::new("jupiter points").unwrap();
        let id = campaign.id;
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);
        assert!(matches!(
            runner.validate_plan(id, &[]),
            Err(FarmError::EmptyPlan)
        ));
    }

    #[test]
    fn a_non_organic_program_is_refused() {
        let campaign = Campaign::new("jupiter points").unwrap();
        let id = campaign.id;
        let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);
        let plan = vec![FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Other,
            mint: types::Mint::legacy(Pubkey::new_unique()),
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(1_000_000),
            program_id: "NotAKnownOrganicProgram1111111111111111111".to_string(),
        }];
        assert!(matches!(
            runner.validate_plan(id, &plan),
            Err(FarmError::RefusedWash(_))
        ));
    }
}
