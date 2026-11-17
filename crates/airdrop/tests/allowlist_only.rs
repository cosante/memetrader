//! Unknown campaigns do not run.

use airdrop::{
    Campaign, CampaignId, CampaignRunner, FarmAction, FarmError, OwnerAllowlistedRunner, WalletRef,
};
use solana_sdk::pubkey::Pubkey;

fn fixture_plan() -> Vec<FarmAction> {
    vec![FarmAction::Swap {
        wallet: WalletRef::owner_default(),
        venue: types::Venue::Jupiter,
        mint: types::Mint::legacy(Pubkey::new_unique()),
        side: types::Side::Buy,
        notional_usd: types::UsdMicros(1_000_000),
        program_id: ix::ids::JUPITER_V6.to_string(),
    }]
}

#[test]
fn a_campaign_id_not_on_the_allowlist_never_runs() {
    let allowlisted = Campaign::new("the only allowlisted campaign").unwrap();
    let runner = OwnerAllowlistedRunner::from_campaigns(vec![allowlisted]);

    // An id nobody allowlisted, not even close to a real one.
    let unknown_id = CampaignId::new();
    let result = runner.validate_plan(unknown_id, &fixture_plan());
    assert!(matches!(result, Err(FarmError::UnknownCampaign(_))));
}

#[test]
fn an_allowlisted_campaign_is_reachable_by_its_own_id() {
    let campaign = Campaign::new("real campaign").unwrap();
    let id = campaign.id;
    let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);

    assert!(runner.campaign(id).is_some());
    assert_eq!(runner.allowed_campaigns().len(), 1);
    assert!(runner.validate_plan(id, &fixture_plan()).is_ok());
}
