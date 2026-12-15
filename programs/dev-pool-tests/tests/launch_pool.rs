//! The launch pool end to end on the compiled program: config by the
//! upgrade authority only, verified-dev gating, fixed-supply and
//! launch-floor checks, the fee split, vesting, the treasury-pinned sweep,
//! the committed tokens held in the program's escrow (sell allowance via
//! `release_tokens`, forfeit + revocation via an early `exit_lock`), and
//! holder claims against a posted snapshot root.

use dev_pool_tests::*;
use devpool_client::{
    build_activate_holder_root, build_claim, build_claim_holder_share, build_deposit_fee,
    build_exit_lock, build_initialize_pool, build_post_holder_root, build_release_tokens,
    build_sweep_ecosystem, build_veto_holder_root, dev_pool_pda, escrow_pda,
};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::signature::Signer;

#[test]
fn only_verified_devs_with_fixed_supply_and_real_terms_open_pools() {
    let mut w = world();
    let _ = &w.admin;

    // Not verified.
    let stranger = funded(&mut w.svm);
    let (m, ata) = launch_mint(&mut w.svm, &stranger, 1_000_000, true);
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &stranger.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&stranger],
        "AccountNotInitialized",
    );

    // Verified, but the mint can still print supply.
    let (m, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, false);
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
        "MintAuthorityActive",
    );

    // Fixed supply, but terms below the launch floor.
    let (m, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(&w.dev.pubkey(), &m, &ata, DAY, 1_000, &w.treasury)],
        &[&w.dev],
        "InvalidVestingDuration",
    );
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            5_000,
            &w.treasury,
        )],
        &[&w.dev],
        "InvalidBps",
    );
    ok(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
    );
    let p = pool(&w.svm, &m);
    assert_eq!(p.committed_lock_amount, 1_000_000);
    assert_eq!(p.escrow, escrow_pda(&m).0);
    assert_eq!(token_balance(&w.svm, &p.escrow), 1_000_000);
    assert_eq!(
        token_balance(&w.svm, &ata),
        0,
        "the whole balance is escrowed"
    );
    assert_eq!(
        (p.ecosystem_bps, p.ecosystem_treasury),
        (ECO_BPS, w.treasury)
    );
}

#[test]
fn fees_split_vest_sweep_then_dump_forfeits_to_snapshot_holders() {
    let mut w = world();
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

    // 10 SOL of fees: 10% ecosystem, 90% to the dev's vesting bucket.
    let payer = funded(&mut w.svm);
    ok(
        &mut w.svm,
        &[build_deposit_fee(
            &payer.pubkey(),
            &mint,
            10 * LAMPORTS_PER_SOL,
        )],
        &[&payer],
    );
    let p = pool(&w.svm, &mint);
    assert_eq!(p.ecosystem_accrued, LAMPORTS_PER_SOL);
    assert_eq!(p.total_deposited, 9 * LAMPORTS_PER_SOL);

    // Half-way through vesting the dev claims half of their bucket.
    warp(&mut w.svm, START + 15 * DAY);
    let before = w.svm.get_balance(&w.dev.pubkey()).unwrap();
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    let claimed = pool(&w.svm, &mint).claimed_lamports;
    assert_eq!(claimed, 9 * LAMPORTS_PER_SOL / 2);
    assert!(w.svm.get_balance(&w.dev.pubkey()).unwrap() > before);

    // Anyone sweeps the ecosystem share, and it can only go to the
    // treasury pinned at launch.
    let cranker = funded(&mut w.svm);
    fails_with(
        &mut w.svm,
        &[build_sweep_ecosystem(
            &cranker.pubkey(),
            &mint,
            &cranker.pubkey(),
        )],
        &[&cranker],
        "WrongTreasury",
    );
    ok(
        &mut w.svm,
        &[build_sweep_ecosystem(&cranker.pubkey(), &mint, &w.treasury)],
        &[&cranker],
    );
    assert_eq!(w.svm.get_balance(&w.treasury).unwrap(), LAMPORTS_PER_SOL);

    // Only the dev can release, and no other account stands in for the
    // escrow.
    let escrow = escrow_pda(&mint).0;
    let other = token_account(&mut w.svm, &cranker, &mint, &cranker.pubkey());
    fails_with(
        &mut w.svm,
        &[build_release_tokens(&cranker.pubkey(), &mint, &other, 1)],
        &[&cranker],
        "NotTheDev",
    );
    let fake_escrow = token_account(&mut w.svm, &cranker, &mint, &w.dev.pubkey());
    let mut ix = build_release_tokens(&w.dev.pubkey(), &mint, &dev_ata, 1);
    ix.accounts[2].pubkey = fake_escrow;
    fails_with(&mut w.svm, &[ix], &[&w.dev], "WrongEscrow");

    // The dev takes back the 10% allowance in two parts; one token more
    // is refused. Selling it does not forfeit anything.
    ok(
        &mut w.svm,
        &[build_release_tokens(
            &w.dev.pubkey(),
            &mint,
            &dev_ata,
            60_000,
        )],
        &[&w.dev],
    );
    ok(
        &mut w.svm,
        &[build_release_tokens(
            &w.dev.pubkey(),
            &mint,
            &dev_ata,
            40_000,
        )],
        &[&w.dev],
    );
    fails_with(
        &mut w.svm,
        &[build_release_tokens(&w.dev.pubkey(), &mint, &dev_ata, 1)],
        &[&w.dev],
        "SellAllowanceExceeded",
    );
    let alice = funded(&mut w.svm);
    let bob = funded(&mut w.svm);
    let alice_ata = token_account(&mut w.svm, &alice, &mint, &alice.pubkey());
    let bob_ata = token_account(&mut w.svm, &bob, &mint, &bob.pubkey());
    transfer_tokens(&mut w.svm, &w.dev, &dev_ata, &alice_ata, 60_000);
    transfer_tokens(&mut w.svm, &w.dev, &dev_ata, &bob_ata, 40_000);
    assert!(!pool(&w.svm, &mint).forfeited);
    assert_eq!(token_balance(&w.svm, &escrow), 900_000);

    // Topping the escrow up does not unlock anything: the allowance is
    // counted against the committed amount, not the live balance.
    transfer_tokens(&mut w.svm, &alice, &alice_ata, &escrow, 10_000);
    fails_with(
        &mut w.svm,
        &[build_release_tokens(&w.dev.pubkey(), &mint, &dev_ata, 1)],
        &[&w.dev],
        "SellAllowanceExceeded",
    );

    // The dev dumps: taking the rest before vesting ends forfeits.
    ok(
        &mut w.svm,
        &[build_exit_lock(&w.dev.pubkey(), &mint, &dev_ata)],
        &[&w.dev],
    );
    assert_eq!(token_balance(&w.svm, &dev_ata), 900_000);
    assert_eq!(
        token_balance(&w.svm, &escrow),
        10_000,
        "only the committed amount leaves"
    );
    fails_with(
        &mut w.svm,
        &[build_exit_lock(&w.dev.pubkey(), &mint, &dev_ata)],
        &[&w.dev],
        "AlreadyForfeited",
    );

    let p = pool(&w.svm, &mint);
    assert!(p.forfeited);
    let unvested = 9 * LAMPORTS_PER_SOL - 9 * LAMPORTS_PER_SOL / 2;
    assert_eq!(p.holder_pool_total, unvested);
    assert!(
        record(&w.svm, &w.dev.pubkey()).revoked,
        "dump revokes verification"
    );

    // The dev cannot vest further, nor open a new pool while revoked.
    warp(&mut w.svm, START + 40 * DAY);
    fails_with(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
        "NothingVestedYet",
    );
    let (m2, ata2) = launch_mint(&mut w.svm, &w.dev, 1_000, true);
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m2,
            &ata2,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
        "DevRevoked",
    );

    // Snapshot: 60/40 split of the forfeited share, posted by the verifier.
    let pool_key = dev_pool_pda(&mint).0;
    let (a_amt, b_amt) = (unvested * 3 / 5, unvested * 2 / 5);
    let (la, lb) = (
        leaf(&pool_key, &alice.pubkey(), a_amt),
        leaf(&pool_key, &bob.pubkey(), b_amt),
    );
    let root = node(&la, &lb);
    fails_with(
        &mut w.svm,
        &[build_post_holder_root(
            &w.verifier.pubkey(),
            &mint,
            root,
            unvested + 1,
        )],
        &[&w.verifier],
        "RootTotalTooHigh",
    );
    fails_with(
        &mut w.svm,
        &[build_post_holder_root(
            &cranker.pubkey(),
            &mint,
            root,
            a_amt + b_amt,
        )],
        &[&cranker],
        "NotVerifier",
    );
    // A wrong root is posted: it waits 24h and the admin vetoes it.
    let wrong = node(&lb, &la);
    let post = |root| build_post_holder_root(&w.verifier.pubkey(), &mint, root, a_amt + b_amt);
    ok(&mut w.svm, &[post(wrong)], &[&w.verifier]);
    assert_eq!(pool(&w.svm, &mint).holder_root_seq, 0, "pending, not live");
    fails_with(
        &mut w.svm,
        &[build_claim_holder_share(
            &alice.pubkey(),
            &mint,
            a_amt,
            &[lb],
        )],
        &[&alice],
        "NoHolderRoot",
    );
    fails_with(
        &mut w.svm,
        &[build_veto_holder_root(&w.verifier.pubkey(), &mint)],
        &[&w.verifier],
        "NotAdmin",
    );
    ok(
        &mut w.svm,
        &[build_veto_holder_root(&w.admin.pubkey(), &mint)],
        &[&w.admin],
    );
    assert_eq!(pool(&w.svm, &mint).pending_root, [0; 32]);

    // The right root goes live only after the dispute window.
    ok(&mut w.svm, &[post(root)], &[&w.verifier]);
    fails_with(
        &mut w.svm,
        &[build_activate_holder_root(&cranker.pubkey(), &mint)],
        &[&cranker],
        "DisputeWindowOpen",
    );
    warp(&mut w.svm, START + 41 * DAY);
    ok(
        &mut w.svm,
        &[build_activate_holder_root(&cranker.pubkey(), &mint)],
        &[&cranker],
    );
    assert_eq!(pool(&w.svm, &mint).holder_root_seq, 1);

    // Alice claims once; a second claim pays nothing.
    let before = w.svm.get_balance(&alice.pubkey()).unwrap();
    ok(
        &mut w.svm,
        &[build_claim_holder_share(
            &alice.pubkey(),
            &mint,
            a_amt,
            &[lb],
        )],
        &[&alice],
    );
    let gained = w.svm.get_balance(&alice.pubkey()).unwrap() + 10_000_000 - before;
    assert!(
        gained >= a_amt,
        "alice got her share (net of receipt rent and fee)"
    );
    fails_with(
        &mut w.svm,
        &[build_claim_holder_share(
            &alice.pubkey(),
            &mint,
            a_amt,
            &[lb],
        )],
        &[&alice],
        "ShareTooSmall",
    );
    // Moving tokens to a fresh wallet does not create a new entitlement:
    // that wallet is not in the snapshot.
    let mallory = funded(&mut w.svm);
    fails_with(
        &mut w.svm,
        &[build_claim_holder_share(
            &mallory.pubkey(),
            &mint,
            a_amt,
            &[lb],
        )],
        &[&mallory],
        "InvalidProof",
    );
    ok(
        &mut w.svm,
        &[build_claim_holder_share(&bob.pubkey(), &mint, b_amt, &[la])],
        &[&bob],
    );
    assert_eq!(
        pool(&w.svm, &mint).holder_pool_lamports,
        unvested - a_amt - b_amt
    );
}

#[test]
fn exit_after_vesting_keeps_the_badge_and_sends_later_fees_to_holders() {
    let mut w = world();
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
    let payer = funded(&mut w.svm);
    ok(
        &mut w.svm,
        &[build_deposit_fee(
            &payer.pubkey(),
            &mint,
            10 * LAMPORTS_PER_SOL,
        )],
        &[&payer],
    );

    // Vesting is over: exiting forfeits nothing unvested and keeps the
    // dev verified, but the pool stops paying the dev.
    warp(&mut w.svm, START + 31 * DAY);
    ok(
        &mut w.svm,
        &[build_exit_lock(&w.dev.pubkey(), &mint, &dev_ata)],
        &[&w.dev],
    );
    assert_eq!(token_balance(&w.svm, &dev_ata), 1_000_000);
    let p = pool(&w.svm, &mint);
    assert!(p.forfeited);
    assert_eq!(p.holder_pool_total, 0);
    assert!(!record(&w.svm, &w.dev.pubkey()).revoked);

    // The fully vested bucket is still the dev's.
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    assert_eq!(pool(&w.svm, &mint).claimed_lamports, 9 * LAMPORTS_PER_SOL);

    // Fees after the exit go to holders.
    ok(
        &mut w.svm,
        &[build_deposit_fee(&payer.pubkey(), &mint, LAMPORTS_PER_SOL)],
        &[&payer],
    );
    assert_eq!(
        pool(&w.svm, &mint).holder_pool_total,
        LAMPORTS_PER_SOL * 9 / 10
    );
    fails_with(
        &mut w.svm,
        &[build_release_tokens(&w.dev.pubkey(), &mint, &dev_ata, 1)],
        &[&w.dev],
        "SellAllowanceExceeded",
    );
}
