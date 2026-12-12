//! Real end-to-end LiteSVM integration test against the actual compiled
//! `programs/dev-pool` on-chain program bytes (`target/deploy/dev_pool.
//! so`, built via `cargo build-sbf` — this standalone `dev-pool-tests`
//! crate exists so litesvm's own tight solana-* pins never force a
//! version downgrade onto the shared root client workspace; see this
//! crate's own `Cargo.toml`). Exercises the full anti-rug Dev Pool
//! lifecycle end to end: initialize -> deposit -> partial vest + claim
//! -> dev dumps -> permissionless `check_dump` forfeits the unvested
//! remainder to the holder pool -> a real holder claims their pro-rata
//! share -> the dev can never claim the forfeited portion.
//!
//! Run with `cargo test` from this directory, after `cargo build-sbf`
//! (run from `../dev-pool`) has produced `../dev-pool/target/deploy/
//! dev_pool.so` — this test panics with a clear message telling you to
//! build it first if the file is missing, rather than silently
//! skipping.

use devpool_client::{
    build_check_dump, build_claim, build_claim_holder_share, build_deposit_fee,
    build_initialize_pool, dev_pool_pda, program_id, vault_pda, DevPoolAccount,
};
use litesvm::LiteSVM;
use solana_sdk::clock::Clock;
use solana_sdk::instruction::Instruction;
use solana_sdk::message::Message;
use solana_sdk::program_pack::Pack;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;
use spl_token::state::{Account as SplTokenAccount, Mint as SplMint};

const PROGRAM_SO: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../dev-pool/target/deploy/dev_pool.so");

fn new_svm_with_program() -> LiteSVM {
    let mut svm = LiteSVM::new();
    let bytes = std::fs::read(PROGRAM_SO).unwrap_or_else(|e| {
        panic!(
            "could not read {PROGRAM_SO} ({e}) — run `cargo build-sbf` inside \
             programs/dev-pool first"
        )
    });
    svm.add_program(program_id(), &bytes);
    svm
}

fn send(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair], payer: &Keypair) {
    let msg = Message::new(ixs, Some(&payer.pubkey()));
    let tx = Transaction::new(signers, msg, svm.latest_blockhash());
    let res = svm.send_transaction(tx);
    assert!(res.is_ok(), "transaction failed: {res:?}");
}

fn create_mint(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint_authority: &solana_sdk::pubkey::Pubkey,
    decimals: u8,
) -> Keypair {
    let mint = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(SplMint::LEN);
    let create_ix = solana_sdk::system_instruction::create_account(
        &payer.pubkey(),
        &mint.pubkey(),
        rent,
        SplMint::LEN as u64,
        &spl_token::id(),
    );
    let init_ix = spl_token::instruction::initialize_mint2(
        &spl_token::id(),
        &mint.pubkey(),
        mint_authority,
        None,
        decimals,
    )
    .unwrap();
    send(svm, &[create_ix, init_ix], &[payer, &mint], payer);
    mint
}

fn create_token_account(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &solana_sdk::pubkey::Pubkey,
    owner: &solana_sdk::pubkey::Pubkey,
) -> Keypair {
    let account = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(SplTokenAccount::LEN);
    let create_ix = solana_sdk::system_instruction::create_account(
        &payer.pubkey(),
        &account.pubkey(),
        rent,
        SplTokenAccount::LEN as u64,
        &spl_token::id(),
    );
    let init_ix = spl_token::instruction::initialize_account3(
        &spl_token::id(),
        &account.pubkey(),
        mint,
        owner,
    )
    .unwrap();
    send(svm, &[create_ix, init_ix], &[payer, &account], payer);
    account
}

fn mint_to(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &solana_sdk::pubkey::Pubkey,
    dest: &solana_sdk::pubkey::Pubkey,
    mint_authority: &Keypair,
    amount: u64,
) {
    let ix = spl_token::instruction::mint_to(
        &spl_token::id(),
        mint,
        dest,
        &mint_authority.pubkey(),
        &[],
        amount,
    )
    .unwrap();
    send(svm, &[ix], &[payer, mint_authority], payer);
}

fn token_balance(svm: &LiteSVM, account: &solana_sdk::pubkey::Pubkey) -> u64 {
    let acc = svm.get_account(account).expect("token account must exist");
    SplTokenAccount::unpack(&acc.data).unwrap().amount
}

fn dev_pool_account(svm: &LiteSVM, mint: &solana_sdk::pubkey::Pubkey) -> DevPoolAccount {
    let (pda, _) = dev_pool_pda(mint);
    let acc = svm.get_account(&pda).expect("dev_pool account must exist");
    DevPoolAccount::decode(&acc.data).expect("dev_pool account must decode")
}

fn warp_clock_to(svm: &mut LiteSVM, unix_timestamp: i64) {
    let mut clock: Clock = svm.get_sysvar();
    clock.unix_timestamp = unix_timestamp;
    svm.set_sysvar(&clock);
}

#[test]
fn full_lifecycle_forfeits_unvested_pool_to_holders_on_dump() {
    let mut svm = new_svm_with_program();

    let dev = Keypair::new();
    let cranker = Keypair::new();
    let holder = Keypair::new();
    for kp in [&dev, &cranker, &holder] {
        svm.airdrop(
            &kp.pubkey(),
            10 * solana_sdk::native_token::LAMPORTS_PER_SOL,
        )
        .unwrap();
    }

    // 1M whole-token supply (decimals irrelevant to this program —
    // it only ever reads raw base-unit `amount`).
    let mint = create_mint(&mut svm, &dev, &dev.pubkey(), 0);
    let dev_token_account = create_token_account(&mut svm, &dev, &mint.pubkey(), &dev.pubkey());
    let holder_token_account =
        create_token_account(&mut svm, &dev, &mint.pubkey(), &holder.pubkey());
    mint_to(
        &mut svm,
        &dev,
        &mint.pubkey(),
        &dev_token_account.pubkey(),
        &dev,
        1_000_000,
    );

    let start_ts = svm.get_sysvar::<Clock>().unix_timestamp;
    let vesting_duration_secs = 1_000i64;
    let allowed_sell_bps = 2_000u16; // dev may sell up to 20% without forfeiting

    // --- initialize_pool ---
    let init_ix = build_initialize_pool(
        &dev.pubkey(),
        &mint.pubkey(),
        &dev_token_account.pubkey(),
        vesting_duration_secs,
        allowed_sell_bps,
    );
    send(&mut svm, &[init_ix], &[&dev], &dev);

    let pool = dev_pool_account(&svm, &mint.pubkey());
    assert_eq!(pool.dev, dev.pubkey());
    assert_eq!(pool.committed_lock_amount, 1_000_000);
    assert!(!pool.forfeited);

    // --- deposit_fee: 1,000,000 lamports into the vault ---
    let deposit_ix = build_deposit_fee(&dev.pubkey(), &mint.pubkey(), 1_000_000);
    send(&mut svm, &[deposit_ix], &[&dev], &dev);

    let (vault, _) = vault_pda(&mint.pubkey());
    assert_eq!(svm.get_balance(&vault).unwrap(), 1_000_000);
    let pool = dev_pool_account(&svm, &mint.pubkey());
    assert_eq!(pool.total_deposited, 1_000_000);

    // --- warp halfway through vesting, dev claims the vested half ---
    warp_clock_to(&mut svm, start_ts + vesting_duration_secs / 2);
    let claim_ix = build_claim(&dev.pubkey(), &mint.pubkey());
    send(&mut svm, &[claim_ix], &[&dev], &dev);

    let pool = dev_pool_account(&svm, &mint.pubkey());
    assert_eq!(
        pool.claimed_lamports, 500_000,
        "dev should have claimed exactly the linearly-vested half"
    );
    assert_eq!(svm.get_balance(&vault).unwrap(), 500_000);

    // --- the dev dumps: sells 90% of their committed balance, well
    // past the 20% allowed_sell_bps tolerance (floor = 800,000) ---
    let dump_ix = spl_token::instruction::transfer(
        &spl_token::id(),
        &dev_token_account.pubkey(),
        &holder_token_account.pubkey(),
        &dev.pubkey(),
        &[],
        900_000,
    )
    .unwrap();
    send(&mut svm, &[dump_ix], &[&dev], &dev);
    assert_eq!(token_balance(&svm, &dev_token_account.pubkey()), 100_000);
    assert_eq!(token_balance(&svm, &holder_token_account.pubkey()), 900_000);

    // --- anyone (the cranker, not the dev) calls check_dump; it
    // detects the dump and permanently forfeits the unvested half ---
    let check_dump_ix = build_check_dump(
        &cranker.pubkey(),
        &mint.pubkey(),
        &dev_token_account.pubkey(),
    );
    send(&mut svm, &[check_dump_ix], &[&cranker], &cranker);

    let pool = dev_pool_account(&svm, &mint.pubkey());
    assert!(
        pool.forfeited,
        "pool must be forfeited after a detected dump"
    );
    assert_eq!(
        pool.holder_pool_lamports, 500_000,
        "exactly the still-unvested half must move to the holder pool"
    );

    // --- the dev can no longer claim anything further: the vested
    // amount is frozen at the forfeiture timestamp, and it was already
    // fully claimed above (500,000 claimed == 500,000 vested-at-freeze) ---
    let claim_after_forfeit_ix = build_claim(&dev.pubkey(), &mint.pubkey());
    let msg = Message::new(&[claim_after_forfeit_ix], Some(&dev.pubkey()));
    let tx = Transaction::new(&[&dev], msg, svm.latest_blockhash());
    let res = svm.send_transaction(tx);
    assert!(
        res.is_err(),
        "a dev claim after total forfeiture-point vesting was already claimed must fail, got {res:?}"
    );

    // --- the real holder (who now holds 900,000 / 1,000,000 of supply)
    // claims their pro-rata share of the forfeited holder pool ---
    let holder_balance_before = svm.get_balance(&holder.pubkey()).unwrap();
    let claim_holder_ix = build_claim_holder_share(
        &holder.pubkey(),
        &mint.pubkey(),
        &holder_token_account.pubkey(),
    );
    send(&mut svm, &[claim_holder_ix], &[&holder], &holder);

    let pool = dev_pool_account(&svm, &mint.pubkey());
    // share = 500_000 * 900_000 / 1_000_000 = 450_000
    assert_eq!(
        pool.holder_pool_lamports, 50_000,
        "450,000 of the 500,000 holder pool was paid out"
    );
    let holder_balance_after = svm.get_balance(&holder.pubkey()).unwrap();
    // The holder is also the fee payer for their own claim transaction
    // (one signature, the standard 5,000-lamport base fee) — net their
    // wallet delta against that real fee rather than against the vault
    // payout directly.
    const BASE_FEE_LAMPORTS: u64 = 5_000;
    assert_eq!(
        holder_balance_after - holder_balance_before + BASE_FEE_LAMPORTS,
        450_000,
        "holder must receive exactly their pro-rata share, net of the one tx fee they paid"
    );

    // No admin-only instruction exists anywhere in this program's IDL —
    // the only two ways lamports ever leave the vault are `claim` (the
    // recorded dev only, capped by vesting) and `claim_holder_share`
    // (any real token holder, capped by their live balance share),
    // both of which this test already exercised end to end.
    assert_eq!(svm.get_balance(&vault).unwrap(), 50_000);
}

#[test]
fn check_dump_is_a_safe_no_op_when_dev_still_holds_enough() {
    let mut svm = new_svm_with_program();
    let dev = Keypair::new();
    let cranker = Keypair::new();
    svm.airdrop(
        &dev.pubkey(),
        10 * solana_sdk::native_token::LAMPORTS_PER_SOL,
    )
    .unwrap();
    svm.airdrop(
        &cranker.pubkey(),
        10 * solana_sdk::native_token::LAMPORTS_PER_SOL,
    )
    .unwrap();

    let mint = create_mint(&mut svm, &dev, &dev.pubkey(), 0);
    let dev_token_account = create_token_account(&mut svm, &dev, &mint.pubkey(), &dev.pubkey());
    mint_to(
        &mut svm,
        &dev,
        &mint.pubkey(),
        &dev_token_account.pubkey(),
        &dev,
        1_000_000,
    );

    let init_ix = build_initialize_pool(
        &dev.pubkey(),
        &mint.pubkey(),
        &dev_token_account.pubkey(),
        1_000,
        2_000,
    );
    send(&mut svm, &[init_ix], &[&dev], &dev);

    // Dev still holds everything — check_dump must be a harmless no-op,
    // never forfeiting a healthy pool.
    let check_dump_ix = build_check_dump(
        &cranker.pubkey(),
        &mint.pubkey(),
        &dev_token_account.pubkey(),
    );
    send(&mut svm, &[check_dump_ix], &[&cranker], &cranker);

    let pool = dev_pool_account(&svm, &mint.pubkey());
    assert!(
        !pool.forfeited,
        "a healthy dev balance must never trigger forfeiture"
    );
}
