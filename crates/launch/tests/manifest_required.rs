//! FP-25-named test: missing team allocation fails `build_create`.

use launch::manifest::{
    Allocation, Disclosure, FeeSchedule, LaunchManifest, PadKind, VestingSchedule,
};
use launch::{pump, LaunchError};
use solana_sdk::pubkey::Pubkey;
use types::Lamports;

fn manifest_missing_team_allocation() -> LaunchManifest {
    LaunchManifest {
        pad: PadKind::PumpFun,
        user: Pubkey::new_unique(),
        mint: Pubkey::new_unique(),
        creator: Pubkey::new_unique(),
        name: "Test Coin".to_string(),
        symbol: "TEST".to_string(),
        uri: "https://example.invalid/meta.json".to_string(),
        allocation: Allocation {
            team_bps: None, // never disclosed
            public_bps: 9500,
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
        initial_buy_lamports: Lamports(0),
        fee_recipient: None,
        is_public: true,
    }
}

#[test]
fn missing_team_allocation_fails_build_create() {
    let manifest = manifest_missing_team_allocation();
    let err = pump::build_create(&manifest).unwrap_err();
    assert!(matches!(
        err,
        LaunchError::IncompleteDisclosure {
            field: "allocation.team_bps"
        }
    ));
}
