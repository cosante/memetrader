//! Buy ix matches a frozen official layout — a fixed, real-shaped byte
//! vector built independently of `ix::pump_buy`'s own encoding, then
//! compared against it field by field (not just round-tripped through
//! `decode`, which `src/pump_buy.rs`'s own unit tests already do).

use ix::pump_buy::{build, PumpBuyParams};
use solana_sdk::pubkey::Pubkey;
use std::str::FromStr;

#[test]
fn buy_ix_matches_a_frozen_official_layout() {
    let user = Pubkey::from_str("83astBRguLMdt2h5U1Tpdq5tjFoJ6noeGwaY3mDLVcri").unwrap();
    let mint = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
    let fee_recipient = Pubkey::from_str("CebN5WGQ4jvEPvsVU4EoHEpgzq1VV7AbicfhtW4xC9iM").unwrap();
    let creator = Pubkey::from_str("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM").unwrap();

    let bundle = build(&PumpBuyParams {
        user,
        mint,
        fee_recipient,
        creator,
        amount: 1_000_000,
        max_sol_cost: 50_000_000,
    })
    .expect("builds");

    assert_eq!(bundle.instructions.len(), 1);
    let ix = &bundle.instructions[0];

    // Program id: the real, fetched pump.fun bonding-curve program.
    assert_eq!(
        ix.program_id.to_string(),
        "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"
    );

    // Data: frozen 24-byte layout — discriminator + amount + max_sol_cost,
    // little-endian, built by hand here (not via `ix::pump_buy` itself)
    // to catch a regression in either the discriminator or the argument
    // order/width.
    let mut expected = vec![102u8, 6, 61, 18, 1, 218, 235, 234];
    expected.extend_from_slice(&1_000_000u64.to_le_bytes());
    expected.extend_from_slice(&50_000_000u64.to_le_bytes());
    assert_eq!(ix.data, expected);

    // Account count and the two accounts whose address this test can
    // state independently of `ix::pump_buy`'s own derivation helpers:
    // the caller-supplied mint/fee_recipient, and the fixed, real
    // event-CPI authority + program accounts at the tail of the list.
    // 16 accounts (not the npm-SDK IDL's 12 — see `src/pump_buy.rs`'s
    // doc comment: this crate's `buy` now matches the real, live,
    // on-chain-fetched IDL instead).
    assert_eq!(ix.accounts.len(), 16);
    assert_eq!(ix.accounts[2].pubkey, mint);
    assert_eq!(ix.accounts[1].pubkey, fee_recipient);
    assert_eq!(
        ix.accounts[10].pubkey.to_string(),
        "Ce6TQqeHC9p8KetsN6JsjHK7UTZk7nasjjnr7XxXp9F1"
    );
    assert_eq!(
        ix.accounts[11].pubkey.to_string(),
        "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P"
    );
    assert_eq!(ix.accounts[6].pubkey, user);
    assert!(ix.accounts[6].is_signer);
    // The 5 accounts added for the live shape: creator_vault (derived
    // from `creator`, not `user`), the two volume accumulators, and the
    // shared fee router's config + program id.
    assert_eq!(
        ix.accounts[9].pubkey,
        ix::pump_buy::creator_vault_pda(&creator)
    );
    assert_eq!(
        ix.accounts[15].pubkey.to_string(),
        "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ"
    );

    // Every account this instruction touches has a stated explanation.
    assert!(bundle.every_account_is_explained());
}
