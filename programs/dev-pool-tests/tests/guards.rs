//! Platform guards on the compiled program (`programs/dev-pool/src/guards.rs`):
//! keeper auto-pay of holder shares, proof-of-shipping milestone vesting,
//! and the rug bounty (report -> confirm -> 24h veto window -> execute).

use dev_pool_tests::*;
use devpool_client::{
    build_attest_milestone, build_claim, build_confirm_dump, build_deposit_fee, build_execute_dump,
    build_exit_lock, build_expire_milestones, build_initialize_pool, build_post_holder_root,
    build_push_holder_share, build_reject_dump, build_report_dump, build_set_milestones,
    dev_pool_pda, dump_report_pda, escrow_pda, milestone_plan_pda, DumpReportAccount,
    MilestonePlanAccount,
};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};

const SOL: u64 = LAMPORTS_PER_SOL;

/// A verified dev's pool with 10 SOL of fees in (9 SOL to the dev bucket).
fn launched(w: &mut World) -> (Pubkey, Pubkey) {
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
        &[build_deposit_fee(&payer.pubkey(), &mint, 10 * SOL)],
        &[&payer],
    );
    assert_eq!(pool(&w.svm, &mint).total_deposited, 9 * SOL);
    (mint, dev_ata)
}

fn plan(w: &World, mint: &Pubkey) -> MilestonePlanAccount {
    let key = milestone_plan_pda(&dev_pool_pda(mint).0).0;
    MilestonePlanAccount::decode(&w.svm.get_account(&key).expect("plan").data).unwrap()
}

fn report(w: &World, mint: &Pubkey) -> Option<DumpReportAccount> {
    let key = dump_report_pda(&dev_pool_pda(mint).0).0;
    let acc = w.svm.get_account(&key)?;
    (!acc.data.is_empty()).then(|| DumpReportAccount::decode(&acc.data).unwrap())
}

fn balance(w: &World, key: &Pubkey) -> u64 {
    w.svm.get_balance(key).unwrap_or(0)
}

fn supply(w: &World, mint: &Pubkey) -> u64 {
    spl_token::state::Mint::unpack(&w.svm.get_account(mint).unwrap().data)
        .unwrap()
        .supply
}

#[test]
fn keeper_pushes_holder_shares_without_holder_signatures() {
    let mut w = world();
    let (mint, dev_ata) = launched(&mut w);
    ok(
        &mut w.svm,
        &[build_exit_lock(&w.dev.pubkey(), &mint, &dev_ata)],
        &[&w.dev],
    );
    let unvested = pool(&w.svm, &mint).holder_pool_total;
    assert_eq!(
        unvested,
        9 * SOL,
        "dump at launch forfeits the whole dev bucket"
    );

    let pool_key = dev_pool_pda(&mint).0;
    // Holders who never touch Parabolic: plain keys, no signatures.
    let (alice, bob) = (Pubkey::new_unique(), Pubkey::new_unique());
    let (a_amt, b_amt) = (unvested * 3 / 5, unvested * 2 / 5);
    let (la, lb) = (leaf(&pool_key, &alice, a_amt), leaf(&pool_key, &bob, b_amt));
    ok(
        &mut w.svm,
        &[build_post_holder_root(
            &w.verifier.pubkey(),
            &mint,
            node(&la, &lb),
            a_amt + b_amt,
        )],
        &[&w.verifier],
    );
    warp(&mut w.svm, START + DAY + 1);

    let keeper = funded(&mut w.svm);
    let keeper_before = balance(&w, &keeper.pubkey());
    fails_with(
        &mut w.svm,
        &[build_push_holder_share(
            &keeper.pubkey(),
            &alice,
            &mint,
            a_amt + 1,
            &[lb],
        )],
        &[&keeper],
        "InvalidProof",
    );
    ok(
        &mut w.svm,
        &[
            build_push_holder_share(&keeper.pubkey(), &alice, &mint, a_amt, &[lb]),
            build_push_holder_share(&keeper.pubkey(), &bob, &mint, b_amt, &[la]),
        ],
        &[&keeper],
    );
    assert_eq!(
        balance(&w, &alice),
        a_amt,
        "paid to the leaf's wallet, unsigned"
    );
    assert_eq!(balance(&w, &bob), b_amt);
    let spent = keeper_before - balance(&w, &keeper.pubkey());
    assert!(
        spent < SOL / 100,
        "the keeper pays rent + fees only, gets nothing: {spent}"
    );
    assert_eq!(pool(&w.svm, &mint).holder_pool_lamports, 0);

    // A second push (or the holder's own claim) pays nothing more.
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[build_push_holder_share(
            &keeper.pubkey(),
            &alice,
            &mint,
            a_amt,
            &[lb],
        )],
        &[&keeper],
        "ShareTooSmall",
    );
    // The dev's own wallet is never a holder here.
    let ld = leaf(&pool_key, &w.dev.pubkey(), 1);
    fails_with(
        &mut w.svm,
        &[build_push_holder_share(
            &keeper.pubkey(),
            &w.dev.pubkey(),
            &mint,
            1,
            &[ld],
        )],
        &[&keeper],
        "DevCannotClaimHolderShare",
    );
}

#[test]
fn milestones_gate_the_dev_share_and_expire_to_holders() {
    let mut w = world();
    let (mint, dev_ata) = launched(&mut w);
    let deadline = START + 20 * DAY;
    let set = |count, bps, deadline| {
        build_set_milestones(&w.dev.pubkey(), &mint, count, bps, deadline, [9; 32])
    };

    let stranger = funded(&mut w.svm);
    fails_with(
        &mut w.svm,
        &[build_set_milestones(
            &stranger.pubkey(),
            &mint,
            4,
            4_000,
            deadline,
            [9; 32],
        )],
        &[&stranger],
        "NotTheDev",
    );
    fails_with(
        &mut w.svm,
        &[set(9, 4_000, deadline)],
        &[&w.dev],
        "InvalidMilestones",
    );
    fails_with(
        &mut w.svm,
        &[set(4, 4_000, START - 1)],
        &[&w.dev],
        "InvalidMilestones",
    );
    // 40% of the dev share on 4 shipped milestones.
    ok(&mut w.svm, &[set(4, 4_000, deadline)], &[&w.dev]);
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[set(4, 4_000, deadline)],
        &[&w.dev],
        "already in use",
    );

    // Half-way: only the open 60% vests by time.
    warp(&mut w.svm, START + 15 * DAY);
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    assert_eq!(pool(&w.svm, &mint).claimed_lamports, 5_400_000_000 / 2);

    fails_with(
        &mut w.svm,
        &[build_attest_milestone(
            &stranger.pubkey(),
            &mint,
            0,
            [1; 32],
        )],
        &[&stranger],
        "NotVerifier",
    );
    fails_with(
        &mut w.svm,
        &[build_attest_milestone(
            &w.verifier.pubkey(),
            &mint,
            4,
            [1; 32],
        )],
        &[&w.verifier],
        "InvalidMilestones",
    );
    ok(
        &mut w.svm,
        &[build_attest_milestone(
            &w.verifier.pubkey(),
            &mint,
            0,
            [1; 32],
        )],
        &[&w.verifier],
    );
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[build_attest_milestone(
            &w.verifier.pubkey(),
            &mint,
            0,
            [1; 32],
        )],
        &[&w.verifier],
        "MilestoneAlreadyAttested",
    );
    let p = plan(&w, &mint);
    assert!(p.is_attested(0) && p.attested() == 1);
    assert_eq!(p.evidence[0], [1; 32]);

    // The attested milestone unlocks its 0.9 SOL at once.
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    assert_eq!(
        pool(&w.svm, &mint).claimed_lamports,
        2_700_000_000 + 900_000_000
    );

    fails_with(
        &mut w.svm,
        &[build_expire_milestones(&stranger.pubkey(), &mint)],
        &[&stranger],
        "MilestoneDeadlineNotReached",
    );
    warp(&mut w.svm, deadline + 1);
    fails_with(
        &mut w.svm,
        &[build_attest_milestone(
            &w.verifier.pubkey(),
            &mint,
            1,
            [2; 32],
        )],
        &[&w.verifier],
        "MilestoneDeadlinePassed",
    );
    // Anyone expires: the 3 unshipped milestones (2.7 SOL) go to holders.
    ok(
        &mut w.svm,
        &[build_expire_milestones(&stranger.pubkey(), &mint)],
        &[&stranger],
    );
    let p = pool(&w.svm, &mint);
    assert_eq!(p.holder_pool_total, 2_700_000_000);
    assert!(!p.forfeited);
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[build_expire_milestones(&stranger.pubkey(), &mint)],
        &[&stranger],
        "NothingToForfeit",
    );
    // Holders can be paid from it without a forfeit.
    let holder = Pubkey::new_unique();
    let pool_key = dev_pool_pda(&mint).0;
    let lh = leaf(&pool_key, &holder, 2_700_000_000);
    ok(
        &mut w.svm,
        &[build_post_holder_root(
            &w.verifier.pubkey(),
            &mint,
            lh,
            2_700_000_000,
        )],
        &[&w.verifier],
    );

    // Later fees: their unshipped part goes to holders on the next expire.
    let payer = funded(&mut w.svm);
    ok(
        &mut w.svm,
        &[build_deposit_fee(&payer.pubkey(), &mint, 10 * SOL)],
        &[&payer],
    );
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[build_expire_milestones(&stranger.pubkey(), &mint)],
        &[&stranger],
    );
    assert_eq!(pool(&w.svm, &mint).holder_pool_total, 5_400_000_000);
    assert_eq!(plan(&w, &mint).credited_to_holders, 5_400_000_000);

    // After vesting the dev has the open part plus one milestone, never more.
    warp(&mut w.svm, START + 31 * DAY);
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    let total = 18 * SOL;
    assert_eq!(
        pool(&w.svm, &mint).claimed_lamports,
        total * 6 / 10 + total * 4 / 10 / 4
    );

    // A late exit forfeits nothing more (all vested or already credited)
    // and keeps the badge; the holder still gets paid by the keeper.
    ok(
        &mut w.svm,
        &[build_exit_lock(&w.dev.pubkey(), &mint, &dev_ata)],
        &[&w.dev],
    );
    assert_eq!(pool(&w.svm, &mint).holder_pool_total, 5_400_000_000);
    assert!(!record(&w.svm, &w.dev.pubkey()).revoked);
    ok(
        &mut w.svm,
        &[build_push_holder_share(
            &stranger.pubkey(),
            &holder,
            &mint,
            2_700_000_000,
            &[],
        )],
        &[&stranger],
    );
    assert_eq!(balance(&w, &holder), 2_700_000_000);
}

#[test]
fn confirmed_dump_report_burns_escrow_pays_bounty_and_revokes_after_veto_window() {
    let mut w = world();
    let (mint, _dev_ata) = launched(&mut w);
    let reporter = funded(&mut w.svm);
    let other = funded(&mut w.svm);
    let escrow = escrow_pda(&mint).0;

    fails_with(
        &mut w.svm,
        &[build_report_dump(&w.dev.pubkey(), &mint, [5; 32])],
        &[&w.dev],
        "DevCannotClaimHolderShare",
    );
    ok(
        &mut w.svm,
        &[build_report_dump(&reporter.pubkey(), &mint, [5; 32])],
        &[&reporter],
    );
    fails_with(
        &mut w.svm,
        &[build_report_dump(&other.pubkey(), &mint, [6; 32])],
        &[&other],
        "already in use",
    );
    let execute =
        |c: &Keypair, r: &Pubkey| build_execute_dump(&c.pubkey(), &mint, &w.dev.pubkey(), r);
    fails_with(
        &mut w.svm,
        &[execute(&other, &reporter.pubkey())],
        &[&other],
        "WrongReportStatus",
    );

    // Confirm: verifier only, bounty capped at 10%.
    fails_with(
        &mut w.svm,
        &[build_confirm_dump(&other.pubkey(), &mint, 500)],
        &[&other],
        "NotVerifier",
    );
    fails_with(
        &mut w.svm,
        &[build_confirm_dump(&w.verifier.pubkey(), &mint, 2_000)],
        &[&w.verifier],
        "BountyTooHigh",
    );
    ok(
        &mut w.svm,
        &[build_confirm_dump(&w.verifier.pubkey(), &mint, 1_000)],
        &[&w.verifier],
    );

    // The admin vetoes inside the window; the verifier cannot undo a
    // confirmation on its own. The report closes, rent back to the reporter.
    fails_with(
        &mut w.svm,
        &[build_reject_dump(
            &w.verifier.pubkey(),
            &mint,
            &reporter.pubkey(),
        )],
        &[&w.verifier],
        "WrongReportStatus",
    );
    ok(
        &mut w.svm,
        &[build_reject_dump(
            &w.admin.pubkey(),
            &mint,
            &reporter.pubkey(),
        )],
        &[&w.admin],
    );
    assert!(report(&w, &mint).is_none());

    // Re-filed with better evidence, confirmed again.
    warp(&mut w.svm, START + DAY);
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[build_report_dump(&reporter.pubkey(), &mint, [7; 32])],
        &[&reporter],
    );
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[build_confirm_dump(&w.verifier.pubkey(), &mint, 1_000)],
        &[&w.verifier],
    );
    fails_with(
        &mut w.svm,
        &[execute(&other, &reporter.pubkey())],
        &[&other],
        "DisputeWindowOpen",
    );

    warp(&mut w.svm, START + 2 * DAY);
    fails_with(
        &mut w.svm,
        &[execute(&other, &other.pubkey())],
        &[&other],
        "WrongReporter",
    );
    let supply_before = supply(&w, &mint);
    let reporter_before = balance(&w, &reporter.pubkey());
    w.svm.expire_blockhash();
    ok(
        &mut w.svm,
        &[execute(&other, &reporter.pubkey())],
        &[&other],
    );

    // 2 of 30 days vested: 0.6 SOL stays the dev's, 8.4 SOL forfeits;
    // the reporter gets 10% of it, holders the rest.
    let unvested = 9 * SOL - 9 * SOL * 2 / 30;
    let bounty = unvested / 10;
    assert_eq!(balance(&w, &reporter.pubkey()) - reporter_before, bounty);
    let p = pool(&w.svm, &mint);
    assert!(p.forfeited);
    assert_eq!(p.holder_pool_total, unvested - bounty);
    assert_eq!(token_balance(&w.svm, &escrow), 0, "escrow burned");
    assert_eq!(
        supply_before - supply(&w, &mint),
        1_000_000,
        "burned, not returned"
    );
    assert!(record(&w.svm, &w.dev.pubkey()).revoked);
    assert_eq!(
        report(&w, &mint).unwrap().status,
        DumpReportAccount::EXECUTED
    );

    // Executed once: no second execution, no new report on this pool.
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[execute(&other, &reporter.pubkey())],
        &[&other],
        "WrongReportStatus",
    );
    w.svm.expire_blockhash();
    fails_with(
        &mut w.svm,
        &[build_report_dump(&other.pubkey(), &mint, [8; 32])],
        &[&other],
        "already in use",
    );

    // The dev keeps only what vested before the forfeit.
    warp(&mut w.svm, START + 40 * DAY);
    ok(
        &mut w.svm,
        &[build_claim(&w.dev.pubkey(), &mint)],
        &[&w.dev],
    );
    assert_eq!(pool(&w.svm, &mint).claimed_lamports, 9 * SOL * 2 / 30);
}
