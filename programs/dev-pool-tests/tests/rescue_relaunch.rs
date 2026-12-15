//! Rescue flow for holders of a coin that rugged outside Parabolic
//! (owner 2026-12-15, item 4; `verified::rescue`). This program gains no
//! new instruction for it — the relaunch's lock is the exact
//! `initialize_pool` every verified launch already uses, and the holder
//! airdrop is plain `system_program::transfer`s — so these tests prove
//! two things against the real compiled program: (1) the relaunch's
//! lock instructions actually execute for a clean, verified "new team"
//! wallet, the same way any other verified launch's lock does; (2) the
//! airdrop builder refuses a wallet the funding graph ties to the
//! rugger, with a reason, and never builds it a transfer instruction —
//! while a clean holder's transfer instruction is well-formed enough to
//! actually land on chain.

use std::collections::BTreeSet;

use dev_pool_tests::*;
use devpool_client::launch::LaunchTerms;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signer;
use verified::rescue::{build_airdrop, build_relaunch, HolderBalance, RelaunchLock};

#[test]
fn relaunch_lock_lands_on_chain_for_a_clean_verified_new_team_wallet() {
    let mut w = world();
    // The "new team" is `w.dev`: already verified and holding a fresh
    // coin's whole supply, exactly like any other verified launch.
    let (mint, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);

    let lock = RelaunchLock {
        pad: devpool_client::Pad::PumpFun,
        new_dev: w.dev.pubkey(),
        new_mint: mint,
        new_dev_token_account: ata,
        dbc_pool: None,
        dbc_config: None,
        terms: LaunchTerms {
            vesting_duration_secs: 90 * DAY,
            allowed_sell_bps: 1_000,
            ecosystem_treasury: w.treasury,
        },
    };
    let ixs = verified::rescue::build_lock_instructions(&lock).expect("builds");
    assert_eq!(ixs.len(), 1, "pump.fun pad is a single initialize_pool, no DBC hand-off");

    ok(&mut w.svm, &ixs, &[&w.dev]);

    let p = pool(&w.svm, &mint);
    assert_eq!(p.dev, w.dev.pubkey());
    assert_eq!(p.committed_lock_amount, 1_000_000, "the relaunch team's whole balance is escrowed");
    assert_eq!(p.ecosystem_treasury, w.treasury);
}

#[test]
fn a_rugger_linked_holder_is_refused_a_transfer_while_a_clean_holder_gets_one_that_actually_lands() {
    let mut w = world();
    let rescue_fund = funded(&mut w.svm); // airdropped 100 SOL by `funded()`
    let clean_holder = Pubkey::new_unique();
    let rugger_linked_holder = Pubkey::new_unique();

    let holders = vec![
        HolderBalance { owner: clean_holder.to_string(), amount: 700 },
        HolderBalance { owner: rugger_linked_holder.to_string(), amount: 300 },
    ];
    let mut rugger_linked = BTreeSet::new();
    rugger_linked.insert(rugger_linked_holder.to_string());

    let (plan, ixs) = build_airdrop(
        &rescue_fund.pubkey(),
        10 * LAMPORTS_PER_SOL,
        1_000, // 10%, the program's own bounty cap
        &holders,
        &rugger_linked,
        0,
    );

    // Refused, not silently dropped.
    assert_eq!(plan.refused.len(), 1);
    assert_eq!(plan.refused[0].wallet, rugger_linked_holder.to_string());
    assert!(plan.refused[0].reason.contains("rugger"));
    // Only the clean holder gets a line and a transfer instruction.
    assert_eq!(plan.lines.len(), 1);
    assert_eq!(plan.lines[0].holder, clean_holder.to_string());
    assert_eq!(ixs.len(), 1);
    assert!(
        ixs.iter().all(|ix| ix.accounts[1].pubkey != rugger_linked_holder),
        "the rugger-linked wallet must never appear as a transfer destination"
    );

    // The one instruction that was built is not just well-formed in
    // theory — it actually lands against the real runtime.
    let before = w.svm.get_balance(&clean_holder).unwrap_or(0);
    ok(&mut w.svm, &ixs, &[&rescue_fund]);
    let after = w.svm.get_balance(&clean_holder).unwrap_or(0);
    assert_eq!(after - before, plan.lines[0].lamports);
    assert_eq!(w.svm.get_balance(&rugger_linked_holder).unwrap_or(0), 0);
}

#[test]
fn build_relaunch_locks_the_new_team_and_airdrops_old_holders_refusing_the_rugger_family() {
    let mut w = world();
    let (mint, ata) = launch_mint(&mut w.svm, &w.dev, 2_000_000, true);
    let rescue_fund = funded(&mut w.svm);
    let (clean, linked) = (Pubkey::new_unique(), Pubkey::new_unique());
    let holders = vec![
        HolderBalance { owner: clean.to_string(), amount: 1 },
        HolderBalance { owner: linked.to_string(), amount: 1 },
    ];
    let mut rugger_linked = BTreeSet::new();
    rugger_linked.insert(linked.to_string());

    let lock = RelaunchLock {
        pad: devpool_client::Pad::PumpFun,
        new_dev: w.dev.pubkey(),
        new_mint: mint,
        new_dev_token_account: ata,
        dbc_pool: None,
        dbc_config: None,
        terms: LaunchTerms {
            vesting_duration_secs: 90 * DAY,
            allowed_sell_bps: 1_000,
            ecosystem_treasury: w.treasury,
        },
    };
    let (build, ixs) = build_relaunch(
        &lock,
        &rescue_fund.pubkey(),
        5 * LAMPORTS_PER_SOL,
        1_000,
        &holders,
        &rugger_linked,
        0,
    )
    .expect("builds");

    assert_eq!(build.lock_instructions, 1);
    assert_eq!(build.airdrop.lines.len(), 1);
    assert_eq!(build.airdrop.refused.len(), 1);
    assert_eq!(ixs.len(), 2, "1 lock ix + 1 airdrop transfer (the linked holder got none)");

    // Signers differ (the new team signs the lock, the rescue fund signs
    // the airdrop), so this harness runs them as two transactions — the
    // same split `parabolic_rescue_relaunch_build`'s own note describes.
    ok(&mut w.svm, &ixs[..build.lock_instructions], &[&w.dev]);
    ok(&mut w.svm, &ixs[build.lock_instructions..], &[&rescue_fund]);

    let p = pool(&w.svm, &mint);
    assert_eq!(p.committed_lock_amount, 2_000_000);
    assert!(w.svm.get_balance(&clean).unwrap_or(0) > 0);
    assert_eq!(w.svm.get_balance(&linked).unwrap_or(0), 0);
}
