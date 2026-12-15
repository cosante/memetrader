//! Client side of `programs/dev-pool/src/guards.rs`: milestone vesting,
//! holder auto-pay and the rug bounty. Account order matches the
//! program's accounts structs; discriminators are checked in `lib.rs`.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::ix::{ix, spl_token_program};
use crate::pda::{
    config_pda, dev_pool_pda, escrow_pda, holder_receipt_pda, program_id, vault_pda,
    verified_dev_pda,
};

pub const SET_MILESTONES_DISCRIMINATOR: [u8; 8] = [200, 178, 249, 11, 70, 59, 88, 148];
pub const ATTEST_MILESTONE_DISCRIMINATOR: [u8; 8] = [229, 167, 0, 150, 64, 211, 237, 151];
pub const EXPIRE_MILESTONES_DISCRIMINATOR: [u8; 8] = [183, 61, 224, 175, 247, 16, 113, 223];
pub const PUSH_HOLDER_SHARE_DISCRIMINATOR: [u8; 8] = [213, 31, 14, 240, 238, 198, 192, 109];
pub const REPORT_DUMP_DISCRIMINATOR: [u8; 8] = [87, 223, 117, 109, 206, 193, 167, 58];
pub const CONFIRM_DUMP_DISCRIMINATOR: [u8; 8] = [93, 245, 200, 161, 220, 76, 110, 93];
pub const REJECT_DUMP_DISCRIMINATOR: [u8; 8] = [171, 67, 161, 36, 229, 70, 60, 36];
pub const EXECUTE_DUMP_DISCRIMINATOR: [u8; 8] = [190, 147, 211, 133, 189, 238, 209, 44];

/// Most milestones a plan holds; largest bounty share (program `math`).
pub const MAX_MILESTONES: u8 = 8;
pub const MAX_BOUNTY_BPS: u16 = 1_000;
pub const DUMP_CONFIRM_DELAY_SECS: i64 = 24 * 3600;

pub fn milestone_plan_pda(dev_pool: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"milestones", dev_pool.as_ref()], &program_id())
}

pub fn dump_report_pda(dev_pool: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dump-report", dev_pool.as_ref()], &program_id())
}

/// The plan PDA of `mint`'s pool (passed to `claim` / `exit_lock` /
/// `execute_dump` whether or not a plan exists).
pub fn milestone_plan_for_mint(mint: &Pubkey) -> Pubkey {
    milestone_plan_pda(&dev_pool_pda(mint).0).0
}

pub fn build_set_milestones(
    dev: &Pubkey,
    mint: &Pubkey,
    count: u8,
    gated_bps: u16,
    deadline: i64,
    plan_hash: [u8; 32],
) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    let mut data = SET_MILESTONES_DISCRIMINATOR.to_vec();
    data.push(count);
    data.extend_from_slice(&gated_bps.to_le_bytes());
    data.extend_from_slice(&deadline.to_le_bytes());
    data.extend_from_slice(&plan_hash);
    ix(
        vec![
            AccountMeta::new(*dev, true),
            AccountMeta::new_readonly(pool, false),
            AccountMeta::new(milestone_plan_pda(&pool).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

pub fn build_attest_milestone(
    verifier: &Pubkey,
    mint: &Pubkey,
    index: u8,
    evidence_hash: [u8; 32],
) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    let mut data = ATTEST_MILESTONE_DISCRIMINATOR.to_vec();
    data.push(index);
    data.extend_from_slice(&evidence_hash);
    ix(
        vec![
            AccountMeta::new_readonly(*verifier, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new_readonly(pool, false),
            AccountMeta::new(milestone_plan_pda(&pool).0, false),
        ],
        data,
    )
}

pub fn build_expire_milestones(cranker: &Pubkey, mint: &Pubkey) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    ix(
        vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(pool, false),
            AccountMeta::new(milestone_plan_pda(&pool).0, false),
        ],
        EXPIRE_MILESTONES_DISCRIMINATOR.to_vec(),
    )
}

/// Keeper auto-pay: `payer` signs and funds the receipt rent, `holder`
/// receives its snapshot share without signing.
pub fn build_push_holder_share(
    payer: &Pubkey,
    holder: &Pubkey,
    mint: &Pubkey,
    cumulative_amount: u64,
    proof: &[[u8; 32]],
) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    let mut data = PUSH_HOLDER_SHARE_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&cumulative_amount.to_le_bytes());
    data.extend_from_slice(&(proof.len() as u32).to_le_bytes());
    for node in proof {
        data.extend_from_slice(node);
    }
    ix(
        vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(*holder, false),
            AccountMeta::new(pool, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(holder_receipt_pda(&pool, holder).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

pub fn build_report_dump(reporter: &Pubkey, mint: &Pubkey, evidence_hash: [u8; 32]) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    let mut data = REPORT_DUMP_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&evidence_hash);
    ix(
        vec![
            AccountMeta::new(*reporter, true),
            AccountMeta::new_readonly(pool, false),
            AccountMeta::new(dump_report_pda(&pool).0, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    )
}

pub fn build_confirm_dump(verifier: &Pubkey, mint: &Pubkey, bounty_bps: u16) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    let mut data = CONFIRM_DUMP_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&bounty_bps.to_le_bytes());
    ix(
        vec![
            AccountMeta::new_readonly(*verifier, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new_readonly(pool, false),
            AccountMeta::new(dump_report_pda(&pool).0, false),
        ],
        data,
    )
}

/// `authority` is the verifier (filed reports) or the admin (any open one).
pub fn build_reject_dump(authority: &Pubkey, mint: &Pubkey, reporter: &Pubkey) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    ix(
        vec![
            AccountMeta::new_readonly(*authority, true),
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new_readonly(pool, false),
            AccountMeta::new(dump_report_pda(&pool).0, false),
            AccountMeta::new(*reporter, false),
        ],
        REJECT_DUMP_DISCRIMINATOR.to_vec(),
    )
}

pub fn build_execute_dump(
    cranker: &Pubkey,
    mint: &Pubkey,
    dev: &Pubkey,
    reporter: &Pubkey,
) -> Instruction {
    let pool = dev_pool_pda(mint).0;
    ix(
        vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(pool, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(escrow_pda(mint).0, false),
            AccountMeta::new(*mint, false),
            AccountMeta::new(verified_dev_pda(dev).0, false),
            AccountMeta::new_readonly(milestone_plan_pda(&pool).0, false),
            AccountMeta::new(dump_report_pda(&pool).0, false),
            AccountMeta::new(*reporter, false),
            AccountMeta::new_readonly(spl_token_program(), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        EXECUTE_DUMP_DISCRIMINATOR.to_vec(),
    )
}

impl crate::DevPoolAccount {
    /// Dev vesting under an optional milestone plan (mirrors the program's
    /// `guards::dev_vested`, clock frozen at a forfeit).
    pub fn vested_with_plan(&self, plan: Option<&crate::MilestonePlanAccount>, now: i64) -> u64 {
        let Some(plan) = plan else {
            return self.vested_at(now);
        };
        let now = if self.forfeited {
            self.forfeited_at
        } else {
            now
        };
        let total = self.total_deposited as u128;
        let gated = (total * plan.gated_bps.min(10_000) as u128 / 10_000) as u64;
        let open = self.total_deposited - gated;
        let open_vested = if self.vesting_duration_secs <= 0 {
            open
        } else {
            let elapsed = (now - self.vesting_start).clamp(0, self.vesting_duration_secs) as u128;
            (open as u128 * elapsed / self.vesting_duration_secs as u128) as u64
        };
        let unlocked = if plan.count == 0 {
            0
        } else {
            (gated as u128 * plan.attested().min(plan.count) as u128 / plan.count as u128) as u64
        };
        open_vested + unlocked
    }

    pub fn dev_claimable_with_plan(
        &self,
        plan: Option<&crate::MilestonePlanAccount>,
        now: i64,
    ) -> u64 {
        self.vested_with_plan(plan, now)
            .saturating_sub(self.claimed_lamports)
    }
}
