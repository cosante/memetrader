//! Shared LiteSVM harness for the checks of the compiled `programs/dev-pool`
//! v2 program (`tests/`). This crate is a standalone Cargo workspace (see
//! `Cargo.toml`). LiteSVM 0.6 runs the Agave 2.2 runtime, which predates
//! SBPF v3 (the toolchain default), so tests load a v0 build of the same
//! source: `cargo build-sbf --arch v0 --sbf-out-dir target/deploy-v0` in
//! `programs/dev-pool`. The program is installed upgradeable so
//! `init_config`'s upgrade-authority check runs for real.

use devpool_client::{
    build_init_config, build_verify_dev, dev_pool_pda, program_id, verified_dev_pda, ConfigArgs,
    DevPoolAccount, VerifiedDevAccount,
};
use litesvm::LiteSVM;
use sha2::{Digest, Sha256};
use solana_sdk::account::Account;
use solana_sdk::bpf_loader_upgradeable::{self, UpgradeableLoaderState};
use solana_sdk::clock::Clock;
use solana_sdk::instruction::Instruction;
use solana_sdk::message::Message;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;
use spl_token::state::{Account as SplTokenAccount, Mint as SplMint};

pub const PROGRAM_SO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../dev-pool/target/deploy-v0/dev_pool.so"
);
pub const DAY: i64 = 24 * 3600;
pub const START: i64 = 1_765_000_000;
pub const ECO_BPS: u16 = 1_000;

/// Installs the program as BPF-upgradeable with `authority` as upgrade
/// authority (ProgramData first, then the Program account pointing at it).
pub fn install_upgradeable(svm: &mut LiteSVM, authority: &Pubkey) {
    let elf = std::fs::read(PROGRAM_SO).unwrap_or_else(|e| {
        panic!(
            "could not read {PROGRAM_SO} ({e}): run `cargo build-sbf --arch v0 \
             --sbf-out-dir target/deploy-v0` in programs/dev-pool"
        )
    });
    let program = program_id();
    let (programdata, _) =
        Pubkey::find_program_address(&[program.as_ref()], &bpf_loader_upgradeable::id());
    let mut pd = bincode::serialize(&UpgradeableLoaderState::ProgramData {
        slot: 0,
        upgrade_authority_address: Some(*authority),
    })
    .unwrap();
    pd.resize(UpgradeableLoaderState::size_of_programdata_metadata(), 0);
    pd.extend_from_slice(&elf);
    let rent = |len| svm.minimum_balance_for_rent_exemption(len);
    let pd_account = Account {
        lamports: rent(pd.len()),
        data: pd,
        owner: bpf_loader_upgradeable::id(),
        executable: false,
        rent_epoch: 0,
    };
    let prog = bincode::serialize(&UpgradeableLoaderState::Program {
        programdata_address: programdata,
    })
    .unwrap();
    let prog_account = Account {
        lamports: rent(prog.len()),
        data: prog,
        owner: bpf_loader_upgradeable::id(),
        executable: true,
        rent_epoch: 0,
    };
    svm.set_account(programdata, pd_account).unwrap();
    svm.set_account(program, prog_account).unwrap();
}

pub fn send(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair]) -> Result<(), String> {
    let msg = Message::new(ixs, Some(&signers[0].pubkey()));
    let tx = Transaction::new(signers, msg, svm.latest_blockhash());
    let out = svm
        .send_transaction(tx)
        .map(|_| ())
        .map_err(|e| e.meta.logs.join("\n"));
    svm.expire_blockhash();
    out
}

pub fn ok(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair]) {
    if let Err(logs) = send(svm, ixs, signers) {
        panic!("transaction failed:\n{logs}");
    }
}

pub fn fails_with(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair], code: &str) {
    match send(svm, ixs, signers) {
        Ok(()) => panic!("expected {code}, transaction succeeded"),
        Err(logs) => assert!(logs.contains(code), "expected {code}, got:\n{logs}"),
    }
}

pub fn warp(svm: &mut LiteSVM, ts: i64) {
    let mut clock: Clock = svm.get_sysvar();
    clock.unix_timestamp = ts;
    svm.set_sysvar(&clock);
}

pub fn funded(svm: &mut LiteSVM) -> Keypair {
    let kp = Keypair::new();
    svm.airdrop(&kp.pubkey(), 100 * LAMPORTS_PER_SOL).unwrap();
    kp
}

pub fn token_account(svm: &mut LiteSVM, payer: &Keypair, mint: &Pubkey, owner: &Pubkey) -> Pubkey {
    let acc = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(SplTokenAccount::LEN);
    ok(
        svm,
        &[
            solana_sdk::system_instruction::create_account(
                &payer.pubkey(),
                &acc.pubkey(),
                rent,
                SplTokenAccount::LEN as u64,
                &spl_token::id(),
            ),
            spl_token::instruction::initialize_account3(
                &spl_token::id(),
                &acc.pubkey(),
                mint,
                owner,
            )
            .unwrap(),
        ],
        &[payer, &acc],
    );
    acc.pubkey()
}

/// A mint with `supply` sent to `dev`'s new account. With `fixed`, the
/// mint authority is revoked afterwards (what Meteora DBC does).
pub fn launch_mint(svm: &mut LiteSVM, dev: &Keypair, supply: u64, fixed: bool) -> (Pubkey, Pubkey) {
    let mint = Keypair::new();
    let rent = svm.minimum_balance_for_rent_exemption(SplMint::LEN);
    ok(
        svm,
        &[
            solana_sdk::system_instruction::create_account(
                &dev.pubkey(),
                &mint.pubkey(),
                rent,
                SplMint::LEN as u64,
                &spl_token::id(),
            ),
            spl_token::instruction::initialize_mint2(
                &spl_token::id(),
                &mint.pubkey(),
                &dev.pubkey(),
                None,
                6,
            )
            .unwrap(),
        ],
        &[dev, &mint],
    );
    let ata = token_account(svm, dev, &mint.pubkey(), &dev.pubkey());
    let mut ixs = vec![spl_token::instruction::mint_to(
        &spl_token::id(),
        &mint.pubkey(),
        &ata,
        &dev.pubkey(),
        &[],
        supply,
    )
    .unwrap()];
    if fixed {
        ixs.push(
            spl_token::instruction::set_authority(
                &spl_token::id(),
                &mint.pubkey(),
                None,
                spl_token::instruction::AuthorityType::MintTokens,
                &dev.pubkey(),
                &[],
            )
            .unwrap(),
        );
    }
    ok(svm, &ixs, &[dev]);
    (mint.pubkey(), ata)
}

pub fn transfer_tokens(
    svm: &mut LiteSVM,
    owner: &Keypair,
    from: &Pubkey,
    to: &Pubkey,
    amount: u64,
) {
    let ix =
        spl_token::instruction::transfer(&spl_token::id(), from, to, &owner.pubkey(), &[], amount)
            .unwrap();
    ok(svm, &[ix], &[owner]);
}

pub fn token_balance(svm: &LiteSVM, account: &Pubkey) -> u64 {
    SplTokenAccount::unpack(&svm.get_account(account).unwrap().data)
        .unwrap()
        .amount
}

pub fn pool(svm: &LiteSVM, mint: &Pubkey) -> DevPoolAccount {
    DevPoolAccount::decode(&svm.get_account(&dev_pool_pda(mint).0).unwrap().data).unwrap()
}

pub fn record(svm: &LiteSVM, dev: &Pubkey) -> VerifiedDevAccount {
    VerifiedDevAccount::decode(&svm.get_account(&verified_dev_pda(dev).0).unwrap().data).unwrap()
}

pub fn leaf(pool: &Pubkey, holder: &Pubkey, amount: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"parabolic-holder-leaf");
    h.update(pool.as_ref());
    h.update(holder.as_ref());
    h.update(amount.to_le_bytes());
    h.finalize().into()
}

pub fn node(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut h = Sha256::new();
    h.update(b"parabolic-holder-node");
    h.update(lo);
    h.update(hi);
    h.finalize().into()
}

pub struct World {
    pub svm: LiteSVM,
    pub admin: Keypair,
    pub verifier: Keypair,
    pub treasury: Pubkey,
    pub dev: Keypair,
}

/// Program installed, config set by the upgrade authority, `dev` verified.
pub fn world() -> World {
    let mut svm = LiteSVM::new();
    let admin = funded(&mut svm);
    let verifier = funded(&mut svm);
    let dev = funded(&mut svm);
    let treasury = Pubkey::new_unique();
    install_upgradeable(&mut svm, &admin.pubkey());
    warp(&mut svm, START);
    let args = ConfigArgs {
        verifier: verifier.pubkey(),
        ecosystem_treasury: treasury,
        ecosystem_bps: ECO_BPS,
        min_verified_score: 10,
    };
    // Someone other than the upgrade authority cannot take the config.
    let stranger = funded(&mut svm);
    fails_with(
        &mut svm,
        &[build_init_config(&stranger.pubkey(), &args)],
        &[&stranger],
        "NotUpgradeAuthority",
    );
    ok(
        &mut svm,
        &[build_init_config(&admin.pubkey(), &args)],
        &[&admin],
    );
    ok(
        &mut svm,
        &[build_verify_dev(
            &verifier.pubkey(),
            &dev.pubkey(),
            50,
            START + 90 * DAY,
            [7; 32],
        )],
        &[&verifier],
    );
    World {
        svm,
        admin,
        verifier,
        treasury,
        dev,
    }
}
