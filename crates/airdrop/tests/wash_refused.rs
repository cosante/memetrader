//! A self-trade farm plan is rejected.

use airdrop::{Campaign, CampaignRunner, FarmAction, FarmError, OwnerAllowlistedRunner, WalletRef};
use solana_sdk::pubkey::Pubkey;

#[test]
fn a_plan_with_a_matching_buy_and_sell_on_one_wallet_is_refused() {
    let campaign = Campaign::new("organic volume campaign").unwrap();
    let id = campaign.id;
    let runner = OwnerAllowlistedRunner::from_campaigns(vec![campaign]);

    let mint = types::Mint::legacy(Pubkey::new_unique());
    let plan = vec![
        FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Jupiter,
            mint,
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(5_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        },
        FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Jupiter,
            mint,
            side: types::Side::Sell,
            notional_usd: types::UsdMicros(5_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        },
    ];

    let result = runner.validate_plan(id, &plan);
    assert!(matches!(result, Err(FarmError::RefusedWash(_))));
}
