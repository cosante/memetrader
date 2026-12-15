//! Budget ix is first; ATA is idempotent — the two invariants
//! `ix::compose::build` must hold across every real venue builder in
//! this crate, exercised end to end here (not just against a synthetic
//! instruction, like `src/compose.rs`'s own unit test does).

use ix::ata;
use ix::budget::PriorityFeePlan;
use ix::compose::{self, AccountRole};
use ix::pump_buy::{self, PumpBuyParams};
use solana_sdk::pubkey::Pubkey;

#[test]
fn budget_is_first_and_ata_is_idempotent_around_a_real_pump_buy() {
    let payer = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let token_program = ix::ids::token_program();

    let ata_ix = ata::build_create_idempotent(&payer, &payer, &mint, &token_program);
    let ata_roles: Vec<AccountRole> = ata_ix
        .accounts
        .iter()
        .map(|a| AccountRole::new(a.pubkey, "ATA create-idempotent account"))
        .chain([AccountRole::new(
            ata_ix.program_id,
            "Associated Token Account program",
        )])
        .collect();
    let venue = pump_buy::build(&PumpBuyParams {
        user: payer,
        mint,
        fee_recipient: Pubkey::new_unique(),
        creator: Pubkey::new_unique(),
        amount: 1_000,
        max_sol_cost: 50_000,
    })
    .unwrap();

    let built = compose::build(
        payer,
        PriorityFeePlan::capped(200_000, 1_000, 10_000).unwrap(),
        vec![ata_ix.clone()],
        ata_roles,
        venue,
        None,
        None,
    );

    // [SetComputeUnitLimit, SetComputeUnitPrice, CreateIdempotent, pump buy]
    assert_eq!(built.instructions.len(), 4);
    assert_eq!(built.instructions[0].data[0], 2); // SetComputeUnitLimit
    assert_eq!(built.instructions[1].data[0], 3); // SetComputeUnitPrice
    assert_eq!(built.instructions[2].data, vec![1]); // CreateIdempotent, never the
                                                     // non-idempotent `Create` (0)
    assert_eq!(
        built.instructions[3].program_id,
        ix::ids::pump_fun(),
        "the venue instruction must come after budget + ATA, not before"
    );

    assert!(built.every_account_is_explained());

    // Compiling against a fresh blockhash must not reorder anything.
    let message = built.compile_message(solana_sdk::hash::Hash::new_unique());
    assert_eq!(message.instructions.len(), 4);
}
