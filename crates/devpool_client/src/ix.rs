//! Raw instruction builders. Account order and Borsh arg order match the
//! `#[derive(Accounts)]` structs and handler signatures in
//! `programs/dev-pool/src/lib.rs` exactly; discriminators are
//! `sha256("global:<name>")[..8]`, checked in `lib.rs` tests.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
// `solana_system_interface::program::id()` returns a different `Address`
// type than the `Pubkey` used everywhere here.
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::pda::{
    config_pda, dev_pool_pda, escrow_pda, holder_receipt_pda, program_data_pda, program_id,
    treasury_registration_pda, vault_pda, verified_dev_pda, SPL_TOKEN_PROGRAM_ID,
};

pub const INIT_CONFIG_DISCRIMINATOR: [u8; 8] = [23, 235, 115, 232, 168, 96, 1, 231];
pub const UPDATE_CONFIG_DISCRIMINATOR: [u8; 8] = [29, 158, 252, 191, 10, 83, 219, 99];
pub const REGISTER_TREASURY_DISCRIMINATOR: [u8; 8] = [92, 138, 83, 179, 120, 40, 252, 157];
pub const VERIFY_DEV_DISCRIMINATOR: [u8; 8] = [53, 243, 220, 3, 48, 199, 14, 5];
pub const REVOKE_DEV_DISCRIMINATOR: [u8; 8] = [201, 156, 201, 219, 236, 65, 54, 168];
pub const INITIALIZE_POOL_DISCRIMINATOR: [u8; 8] = [95, 180, 10, 172, 84, 174, 232, 40];
pub const DEPOSIT_FEE_DISCRIMINATOR: [u8; 8] = [11, 51, 105, 140, 198, 229, 7, 77];
pub const CLAIM_DISCRIMINATOR: [u8; 8] = [62, 198, 214, 193, 213, 159, 108, 210];
pub const RELEASE_TOKENS_DISCRIMINATOR: [u8; 8] = [94, 13, 10, 16, 170, 196, 230, 42];
pub const EXIT_LOCK_DISCRIMINATOR: [u8; 8] = [236, 149, 200, 237, 93, 225, 115, 12];
pub const ACTIVATE_HOLDER_ROOT_DISCRIMINATOR: [u8; 8] = [253, 37, 155, 120, 205, 173, 160, 181];
pub const VETO_HOLDER_ROOT_DISCRIMINATOR: [u8; 8] = [159, 108, 49, 147, 214, 65, 189, 24];
pub const CLAIM_HOLDER_SHARE_DISCRIMINATOR: [u8; 8] = [205, 94, 8, 212, 51, 203, 55, 183];
pub const POST_HOLDER_ROOT_DISCRIMINATOR: [u8; 8] = [194, 133, 38, 130, 242, 86, 243, 122];
pub const SWEEP_ECOSYSTEM_DISCRIMINATOR: [u8; 8] = [91, 7, 167, 193, 225, 79, 184, 131];

/// Settings written by `init_config` / `update_config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigArgs {
    pub verifier: Pubkey,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
    pub min_verified_score: u16,
}

impl ConfigArgs {
    fn encode_into(&self, data: &mut Vec<u8>) {
        data.extend_from_slice(self.verifier.as_ref());
        data.extend_from_slice(self.ecosystem_treasury.as_ref());
        data.extend_from_slice(&self.ecosystem_bps.to_le_bytes());
        data.extend_from_slice(&self.min_verified_score.to_le_bytes());
    }
}

pub(crate) fn ix(accounts: Vec<AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: program_id(),
        accounts,
        data,
    }
}

/// One-time setup; `admin` must be the program's upgrade authority. Also
/// registers `args.ecosystem_treasury` (see `build_register_treasury`), so
/// the program default is usable by `build_initialize_pool` right away.
pub fn build_init_config(admin: &Pubkey, args: &ConfigArgs) -> Instruction {
    let mut data = INIT_CONFIG_DISCRIMINATOR.to_vec();
    args.encode_into(&mut data);
    ix(
        vec![
            AccountMeta::new(*admin, true),
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(program_id(), false),
            AccountMeta::new_readonly(program_data_pda().0, false),
            AccountMeta::new(treasury_registration_pda(&args.ecosystem_treasury).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

/// Applies to pools opened after it lands; existing pools keep their split.
/// Also (re)registers `args.ecosystem_treasury`, like `build_init_config`.
pub fn build_update_config(admin: &Pubkey, new_admin: &Pubkey, args: &ConfigArgs) -> Instruction {
    let mut data = UPDATE_CONFIG_DISCRIMINATOR.to_vec();
    data.extend_from_slice(new_admin.as_ref());
    args.encode_into(&mut data);
    ix(
        vec![
            AccountMeta::new(*admin, true),
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new(treasury_registration_pda(&args.ecosystem_treasury).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

/// Admin-only: approves (or revokes) one more ecosystem-share destination
/// beyond the program default — in practice a Superteam chapter's
/// `pool_wallet` (`parabolic_index::chapters::register`).
pub fn build_register_treasury(admin: &Pubkey, treasury: &Pubkey, active: bool) -> Instruction {
    let mut data = REGISTER_TREASURY_DISCRIMINATOR.to_vec();
    data.extend_from_slice(treasury.as_ref());
    data.push(active as u8);
    ix(
        vec![
            AccountMeta::new(*admin, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(treasury_registration_pda(treasury).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

/// Verifier records or renews a builder. `evidence_hash` is the sha256 of
/// the off-chain evidence bundle (`crates/verified`).
pub fn build_verify_dev(
    verifier: &Pubkey,
    dev: &Pubkey,
    score: u16,
    expires_at: i64,
    evidence_hash: [u8; 32],
) -> Instruction {
    let mut data = VERIFY_DEV_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&score.to_le_bytes());
    data.extend_from_slice(&expires_at.to_le_bytes());
    data.extend_from_slice(&evidence_hash);
    ix(
        vec![
            AccountMeta::new(*verifier, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new_readonly(*dev, false),
            AccountMeta::new(verified_dev_pda(dev).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

pub fn build_revoke_dev(verifier: &Pubkey, dev: &Pubkey) -> Instruction {
    ix(
        vec![
            AccountMeta::new_readonly(*verifier, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(verified_dev_pda(dev).0, false),
        ],
        REVOKE_DEV_DISCRIMINATOR.to_vec(),
    )
}

pub(crate) fn spl_token_program() -> Pubkey {
    SPL_TOKEN_PROGRAM_ID
        .parse()
        .expect("hardcoded token program id")
}

/// Opens the pool for `mint` and moves the dev's whole balance in
/// `dev_token_account` into the pool's escrow. The program rejects it
/// unless `dev` holds a live `VerifiedDev` record and the mint is a legacy
/// SPL mint with no mint or freeze authority.
/// `ecosystem_treasury` must already be an active `TreasuryRegistration`
/// (the program default from `build_init_config`/`build_update_config`, or
/// one `build_register_treasury` added — typically a chapter's
/// `pool_wallet`), or the program refuses with `TreasuryNotRegistered`.
pub fn build_initialize_pool(
    dev: &Pubkey,
    mint: &Pubkey,
    dev_token_account: &Pubkey,
    vesting_duration_secs: i64,
    allowed_sell_bps: u16,
    ecosystem_treasury: &Pubkey,
) -> Instruction {
    let mut data = INITIALIZE_POOL_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&vesting_duration_secs.to_le_bytes());
    data.extend_from_slice(&allowed_sell_bps.to_le_bytes());
    ix(
        vec![
            AccountMeta::new(*dev, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new_readonly(verified_dev_pda(dev).0, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*dev_token_account, false),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(escrow_pda(mint).0, false),
            AccountMeta::new_readonly(*ecosystem_treasury, false),
            AccountMeta::new_readonly(treasury_registration_pda(ecosystem_treasury).0, false),
            AccountMeta::new_readonly(spl_token_program(), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

/// Anyone (launchpad fee router, bot) pays trading fees into the pool; the
/// program splits them dev / holders / ecosystem.
pub fn build_deposit_fee(payer: &Pubkey, mint: &Pubkey, amount: u64) -> Instruction {
    let mut data = DEPOSIT_FEE_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    ix(
        vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

pub fn build_claim(dev: &Pubkey, mint: &Pubkey) -> Instruction {
    ix(
        vec![
            AccountMeta::new(*dev, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new_readonly(crate::guards::milestone_plan_for_mint(mint), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        CLAIM_DISCRIMINATOR.to_vec(),
    )
}

/// The dev takes `amount` committed tokens back from the escrow into
/// `destination` (any token account of the mint). Capped on-chain at the
/// sell tolerance minus earlier releases.
pub fn build_release_tokens(
    dev: &Pubkey,
    mint: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    let mut data = RELEASE_TOKENS_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    ix(
        vec![
            AccountMeta::new_readonly(*dev, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(escrow_pda(mint).0, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(spl_token_program(), false),
        ],
        data,
    )
}

/// The dev takes the whole escrow back. Forfeits the pool to holders, and
/// before vesting ends revokes the dev's verification.
pub fn build_exit_lock(dev: &Pubkey, mint: &Pubkey, destination: &Pubkey) -> Instruction {
    ix(
        vec![
            AccountMeta::new_readonly(*dev, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(escrow_pda(mint).0, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(verified_dev_pda(dev).0, false),
            AccountMeta::new_readonly(crate::guards::milestone_plan_for_mint(mint), false),
            AccountMeta::new_readonly(spl_token_program(), false),
        ],
        EXIT_LOCK_DISCRIMINATOR.to_vec(),
    )
}

/// Verifier posts a cumulative holder snapshot root for a forfeited pool.
/// It becomes claimable after the 24h dispute window
/// (`build_activate_holder_root`, or the first claim after it).
pub fn build_post_holder_root(
    verifier: &Pubkey,
    mint: &Pubkey,
    root: [u8; 32],
    cumulative_total: u64,
) -> Instruction {
    let mut data = POST_HOLDER_ROOT_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&root);
    data.extend_from_slice(&cumulative_total.to_le_bytes());
    ix(
        vec![
            AccountMeta::new_readonly(*verifier, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(dev_pool_pda(mint).0, false),
        ],
        data,
    )
}

/// Permissionless: activates a pending holder root whose window passed.
pub fn build_activate_holder_root(cranker: &Pubkey, mint: &Pubkey) -> Instruction {
    ix(
        vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
        ],
        ACTIVATE_HOLDER_ROOT_DISCRIMINATOR.to_vec(),
    )
}

/// The config admin drops a pending holder root inside its window.
pub fn build_veto_holder_root(admin: &Pubkey, mint: &Pubkey) -> Instruction {
    ix(
        vec![
            AccountMeta::new_readonly(*admin, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(dev_pool_pda(mint).0, false),
        ],
        VETO_HOLDER_ROOT_DISCRIMINATOR.to_vec(),
    )
}

/// Holder claims their snapshot entitlement. `cumulative_amount` and
/// `proof` come from the keeper's published claims file.
pub fn build_claim_holder_share(
    holder: &Pubkey,
    mint: &Pubkey,
    cumulative_amount: u64,
    proof: &[[u8; 32]],
) -> Instruction {
    let dev_pool = dev_pool_pda(mint).0;
    let mut data = CLAIM_HOLDER_SHARE_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&cumulative_amount.to_le_bytes());
    data.extend_from_slice(&(proof.len() as u32).to_le_bytes());
    for node in proof {
        data.extend_from_slice(node);
    }
    ix(
        vec![
            AccountMeta::new(*holder, true),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(holder_receipt_pda(&dev_pool, holder).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

/// Permissionless crank: moves the accrued ecosystem share to the treasury
/// snapshotted on the pool at launch.
pub fn build_sweep_ecosystem(
    cranker: &Pubkey,
    mint: &Pubkey,
    ecosystem_treasury: &Pubkey,
) -> Instruction {
    ix(
        vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(*ecosystem_treasury, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        SWEEP_ECOSYSTEM_DISCRIMINATOR.to_vec(),
    )
}
