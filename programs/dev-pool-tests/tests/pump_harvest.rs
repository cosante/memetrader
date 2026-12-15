//! The pump.fun creator-fee route against pump.fun's own deployed program
//! bytes: this launch's `dbc-creator` PDA (the identity `harvest_dbc_fees`/
//! `harvest_damm_v2_fees` already use) accrues a pump.fun creator fee in
//! its own `creator_vault`, and `harvest_pump_fees` claims it through a
//! real CPI and splits it exactly like `harvest_dbc_fees`
//! (MEME-PARABOLIC-DEV-FEE-CAPTURE; `programs/dev-pool/src/pump_fun.rs`
//! documents the live IDL this was built from).
//!
//! **What this test does and does not prove**: it proves the *harvest*
//! mechanism — the CPI, the account derivation, the credit split — is
//! real against the real pump.fun bytecode, by directly seeding the PDA's
//! `creator_vault` as if a trade had already accrued a fee there. It does
//! **not** prove any real pump.fun launch's creator is actually this PDA
//! today: `devpool_client::pump_create`'s own doc comment says a
//! `pad=pump_fun` launch's pump.fun `creator` is set to the dev's own
//! wallet, not to this PDA (no `attach_pump_pool`-equivalent hand-off
//! exists yet — see `docs/product/PARABOLIC-DEV-ECONOMICS.md` §4).
//!
//! Needs the deployed program binary (not committed):
//! `solana program dump -u mainnet-beta 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P fixtures/pump_fun.so`

use dev_pool_tests::*;
use devpool_client::build_initialize_pool;
use devpool_client::dbc::dbc_creator_pda;
use devpool_client::pump_fees::{
    build_harvest_pump_fees, pump_creator_vault_pda, pump_fun_program_id,
};
use litesvm::LiteSVM;
use solana_sdk::account::Account;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::signature::Signer;

const PUMP_FUN_SO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/pump_fun.so");

fn install_pump_fun(svm: &mut LiteSVM) {
    let bytes = std::fs::read(PUMP_FUN_SO).unwrap_or_else(|e| {
        panic!(
            "could not read {PUMP_FUN_SO} ({e}): run `solana program dump -u mainnet-beta \
             6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P fixtures/pump_fun.so` in this crate's \
             directory (see this file's header)"
        )
    });
    svm.add_program(pump_fun_program_id(), &bytes);
}

#[test]
fn pump_creator_fee_claim_credits_the_vault_and_dev_vesting_like_dbc_does() {
    let mut w = world();
    install_pump_fun(&mut w.svm);
    let (mint, dev_ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    ok(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &mint,
            &dev_ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
    );

    // pump.fun's own `creator_vault` PDA: a plain, zero-data, System-
    // owned lamport holder (no backing `#[account]` struct — see
    // `programs/dev-pool/src/pump_fun.rs`'s doc comment), seeded off this
    // launch's own `dbc-creator` PDA, exactly as if a real pump.fun trade
    // had accrued a creator fee there for this program's registered
    // `creator`.
    let creator = dbc_creator_pda(&mint).0;
    let pump_vault = pump_creator_vault_pda(&creator);
    let fee = 2 * LAMPORTS_PER_SOL;
    let base_rent = w.svm.minimum_balance_for_rent_exemption(0);
    w.svm
        .set_account(
            pump_vault,
            Account {
                lamports: base_rent + fee,
                data: vec![],
                owner: solana_sdk::system_program::id(),
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();

    let vault = devpool_client::vault_pda(&mint).0;
    let vault_before = w.svm.get_balance(&vault).unwrap_or(0);
    let cranker = funded(&mut w.svm);
    let cranker_before = w.svm.get_balance(&cranker.pubkey()).unwrap();
    let ix = build_harvest_pump_fees(&cranker.pubkey(), &mint);
    ok(&mut w.svm, &[ix], &[&cranker]);

    let p = pool(&w.svm, &mint);
    assert_eq!(p.ecosystem_accrued, fee / 10, "10% to the ecosystem bucket");
    assert_eq!(
        p.total_deposited,
        fee - fee / 10,
        "90% to the dev's vesting bucket — the dev's vested claimable grows exactly like a DBC harvest"
    );
    assert_eq!(
        w.svm.get_balance(&vault).unwrap() - vault_before,
        fee,
        "all of it lands in the vault"
    );
    assert_eq!(
        w.svm.get_balance(&pump_vault).unwrap_or(0),
        base_rent,
        "pump.fun's creator_vault is drained down to its own rent reserve"
    );
    // The cranker only pays the tx fee: this harvest needs no temporary
    // token account the way the DBC/DAMM WSOL harvests do.
    let spent = cranker_before - w.svm.get_balance(&cranker.pubkey()).unwrap();
    assert!(spent <= 20_000, "cranker spent {spent}");

    // Nothing left: a second harvest is refused, same error the DBC and
    // DAMM v2 harvest paths give when there is nothing to claim.
    let ix = build_harvest_pump_fees(&cranker.pubkey(), &mint);
    fails_with(&mut w.svm, &[ix], &[&cranker], "NothingToHarvest");
}
