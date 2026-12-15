//! Platform guards added on top of the v2 launch pool, each in its own
//! accounts so the `DevPool` layout (and every pool already on chain)
//! stays as it is:
//!
//! - **Proof-of-shipping vesting** (`MilestonePlan`): a dev opts part of
//!   the fee share into milestones the verifier attests; unattested at
//!   the deadline, that part goes to holders.
//! - **Holder auto-pay** (`push_holder_share`): anyone (the keeper) sends a
//!   holder their snapshot share; the holder signs nothing, and the money
//!   can only go to the wallet in the merkle leaf.
//! - **Rug bounty** (`DumpReport`): anyone reports a dump the escrow
//!   cannot see (sibling wallets, off-pool sells). The verifier confirms,
//!   the admin has 24h to veto, then anyone executes: the pool forfeits,
//!   the escrow is burned, the dev's verification is revoked, and the
//!   reporter gets at most `MAX_BOUNTY_BPS` of the forfeited share.

use anchor_lang::prelude::*;
use anchor_spl::token::Token;
use anchor_spl::token_interface::{Mint, TokenAccount};

use crate::math::{self, bps_of, milestone_forfeitable, vested_amount, vested_with_milestones};
use crate::state::{Config, DevPool, DumpReport, HolderReceipt, MilestonePlan, VerifiedDev};
use crate::DevPoolError;

/// The pool's milestone plan, if the dev opted in. `acc` is always the
/// plan PDA (seeds checked by the caller's accounts struct), so a dev
/// cannot dodge the plan by passing another account.
pub fn load_plan(acc: &AccountInfo, pool: &Pubkey) -> Result<Option<MilestonePlan>> {
    if acc.owner != &crate::ID || acc.data_is_empty() {
        return Ok(None);
    }
    let plan = MilestonePlan::try_deserialize(&mut &acc.data.borrow()[..])?;
    require_keys_eq!(plan.pool, *pool, DevPoolError::WrongMilestonePlan);
    Ok(Some(plan))
}

/// What the dev has vested at `now`, with or without a plan.
pub fn dev_vested(pool: &DevPool, plan: Option<&MilestonePlan>, now: i64) -> u64 {
    match plan {
        None => vested_amount(
            pool.total_deposited,
            pool.vesting_start,
            pool.vesting_duration_secs,
            now,
        ),
        Some(p) => vested_with_milestones(
            pool.total_deposited,
            pool.vesting_start,
            pool.vesting_duration_secs,
            now,
            p.gated_bps,
            p.count,
            p.attested(),
        ),
    }
}

/// Marks the pool forfeited at `now` and returns the dev share not yet
/// vested and not already handed to holders by an expired plan. The
/// caller credits it (all to holders, or a bounty first).
pub fn forfeit(pool: &mut DevPool, plan: Option<&MilestonePlan>, now: i64) -> u64 {
    let vested = dev_vested(pool, plan, now);
    let already = plan.map_or(0, |p| p.credited_to_holders);
    pool.forfeited = true;
    pool.forfeited_at = now;
    pool.total_deposited
        .saturating_sub(vested)
        .saturating_sub(already)
}

pub fn set_milestones_handler(
    ctx: Context<SetMilestones>,
    count: u8,
    gated_bps: u16,
    deadline: i64,
    plan_hash: [u8; 32],
) -> Result<()> {
    require!(
        !ctx.accounts.dev_pool.forfeited,
        DevPoolError::AlreadyForfeited
    );
    require!(
        (1..=math::MAX_MILESTONES).contains(&count),
        DevPoolError::InvalidMilestones
    );
    require!(
        gated_bps > 0 && gated_bps as u64 <= math::BPS_DENOMINATOR,
        DevPoolError::InvalidMilestones
    );
    let now = Clock::get()?.unix_timestamp;
    require!(deadline > now, DevPoolError::InvalidMilestones);
    let plan = &mut ctx.accounts.milestone_plan;
    plan.pool = ctx.accounts.dev_pool.key();
    plan.gated_bps = gated_bps;
    plan.count = count;
    plan.attested_mask = 0;
    plan.deadline = deadline;
    plan.plan_hash = plan_hash;
    plan.evidence = [[0; 32]; 8];
    plan.credited_to_holders = 0;
    plan.bump = ctx.bumps.milestone_plan;
    emit!(MilestonesSet {
        mint: ctx.accounts.dev_pool.mint,
        count,
        gated_bps,
        deadline,
        plan_hash,
    });
    Ok(())
}

pub fn attest_milestone_handler(
    ctx: Context<AttestMilestone>,
    index: u8,
    evidence_hash: [u8; 32],
) -> Result<()> {
    require!(
        !ctx.accounts.dev_pool.forfeited,
        DevPoolError::AlreadyForfeited
    );
    let now = Clock::get()?.unix_timestamp;
    let plan = &mut ctx.accounts.milestone_plan;
    require!(index < plan.count, DevPoolError::InvalidMilestones);
    require!(!plan.expired(now), DevPoolError::MilestoneDeadlinePassed);
    let bit = 1u8 << index;
    require!(
        plan.attested_mask & bit == 0,
        DevPoolError::MilestoneAlreadyAttested
    );
    plan.attested_mask |= bit;
    plan.evidence[index as usize] = evidence_hash;
    emit!(MilestoneAttested {
        mint: ctx.accounts.dev_pool.mint,
        index,
        attested: plan.attested(),
        count: plan.count,
        evidence_hash,
    });
    Ok(())
}

/// Permissionless after the deadline: credits holders with the gated
/// share no milestone unlocked. Repeatable as later fees arrive.
pub fn expire_milestones_handler(ctx: Context<ExpireMilestones>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let plan = &mut ctx.accounts.milestone_plan;
    require!(plan.expired(now), DevPoolError::MilestoneDeadlineNotReached);
    let pool = &mut ctx.accounts.dev_pool;
    require!(!pool.forfeited, DevPoolError::AlreadyForfeited);
    let forfeitable = milestone_forfeitable(
        pool.total_deposited,
        plan.gated_bps,
        plan.count,
        plan.attested(),
    );
    let credit = forfeitable.saturating_sub(plan.credited_to_holders);
    require!(credit > 0, DevPoolError::NothingToForfeit);
    crate::credit_holders(pool, credit)?;
    plan.credited_to_holders = forfeitable;
    emit!(MilestonesExpired {
        mint: pool.mint,
        attested: plan.attested(),
        count: plan.count,
        credited: credit,
        credited_total: forfeitable,
    });
    Ok(())
}

pub fn push_holder_share_handler(
    ctx: Context<PushHolderShare>,
    cumulative_amount: u64,
    proof: Vec<[u8; 32]>,
) -> Result<()> {
    let accounts = ctx.accounts;
    crate::pay_holder_share(
        &mut accounts.dev_pool,
        &accounts.vault,
        &accounts.holder.to_account_info(),
        &mut accounts.receipt,
        ctx.bumps.receipt,
        &accounts.system_program,
        cumulative_amount,
        &proof,
    )
}

pub fn report_dump_handler(ctx: Context<ReportDump>, evidence_hash: [u8; 32]) -> Result<()> {
    require!(
        !ctx.accounts.dev_pool.forfeited,
        DevPoolError::AlreadyForfeited
    );
    let now = Clock::get()?.unix_timestamp;
    let report = &mut ctx.accounts.report;
    report.pool = ctx.accounts.dev_pool.key();
    report.reporter = ctx.accounts.reporter.key();
    report.evidence_hash = evidence_hash;
    report.filed_at = now;
    report.status = DumpReport::FILED;
    report.confirmed_at = 0;
    report.bounty_bps = 0;
    report.bump = ctx.bumps.report;
    emit!(DumpReported {
        mint: ctx.accounts.dev_pool.mint,
        reporter: report.reporter,
        evidence_hash,
    });
    Ok(())
}

pub fn confirm_dump_handler(ctx: Context<ConfirmDump>, bounty_bps: u16) -> Result<()> {
    require!(
        !ctx.accounts.dev_pool.forfeited,
        DevPoolError::AlreadyForfeited
    );
    require!(
        bounty_bps <= math::MAX_BOUNTY_BPS,
        DevPoolError::BountyTooHigh
    );
    let report = &mut ctx.accounts.report;
    require!(
        report.status == DumpReport::FILED,
        DevPoolError::WrongReportStatus
    );
    let now = Clock::get()?.unix_timestamp;
    report.status = DumpReport::CONFIRMED;
    report.confirmed_at = now;
    report.bounty_bps = bounty_bps;
    emit!(DumpConfirmed {
        mint: ctx.accounts.dev_pool.mint,
        bounty_bps,
        executable_at: now.saturating_add(math::DUMP_CONFIRM_DELAY_SECS),
    });
    Ok(())
}

/// The verifier rejects a filed report, or the admin vetoes a filed or
/// confirmed one. The report closes (rent back to the reporter), so a
/// better-evidenced report can be filed.
pub fn reject_dump_handler(ctx: Context<RejectDump>) -> Result<()> {
    let signer = ctx.accounts.authority.key();
    let config = &ctx.accounts.config;
    let report = &ctx.accounts.report;
    let allowed = match report.status {
        DumpReport::FILED => signer == config.verifier || signer == config.admin,
        DumpReport::CONFIRMED => signer == config.admin,
        _ => false,
    };
    require!(allowed, DevPoolError::WrongReportStatus);
    emit!(DumpRejected {
        mint: ctx.accounts.dev_pool.mint,
        by: signer,
    });
    Ok(())
}

pub fn execute_dump_handler(ctx: Context<ExecuteDump>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let report = &ctx.accounts.report;
    require!(
        report.status == DumpReport::CONFIRMED,
        DevPoolError::WrongReportStatus
    );
    require!(
        now >= report
            .confirmed_at
            .saturating_add(math::DUMP_CONFIRM_DELAY_SECS),
        DevPoolError::DisputeWindowOpen
    );
    require!(
        !ctx.accounts.dev_pool.forfeited,
        DevPoolError::AlreadyForfeited
    );
    let bounty_bps = report.bounty_bps;

    // Burn what is still in the escrow: the dev never gets it back.
    let pool = &ctx.accounts.dev_pool;
    let remaining = pool
        .committed_lock_amount
        .saturating_sub(pool.released_tokens);
    if remaining > 0 {
        let seeds: &[&[u8]] = &[b"dev-pool", pool.mint.as_ref(), &[pool.bump]];
        anchor_spl::token_interface::burn(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                anchor_spl::token_interface::Burn {
                    mint: ctx.accounts.mint.to_account_info(),
                    from: ctx.accounts.escrow.to_account_info(),
                    authority: ctx.accounts.dev_pool.to_account_info(),
                },
                &[seeds],
            ),
            remaining,
        )?;
    }

    let plan = load_plan(&ctx.accounts.milestone_plan, &ctx.accounts.dev_pool.key())?;
    let pool = &mut ctx.accounts.dev_pool;
    pool.released_tokens = pool.committed_lock_amount;
    let unvested = forfeit(pool, plan.as_ref(), now);
    let bounty = bps_of(unvested, bounty_bps).min(crate::spendable(&ctx.accounts.vault, pool));
    if bounty > 0 {
        crate::pay_from_vault(
            &ctx.accounts.vault,
            &ctx.accounts.reporter.to_account_info(),
            &ctx.accounts.system_program,
            pool,
            bounty,
        )?;
    }
    crate::credit_holders(pool, unvested - bounty)?;

    let record = &mut ctx.accounts.verified_dev;
    record.revoked = true;
    ctx.accounts.report.status = DumpReport::EXECUTED;

    let mint = ctx.accounts.dev_pool.mint;
    emit!(crate::PoolForfeited {
        mint,
        tokens_released: 0,
        forfeited_unvested: unvested,
        early: true,
    });
    emit!(DumpExecuted {
        mint,
        reporter: ctx.accounts.report.reporter,
        bounty,
        to_holders: unvested - bounty,
        tokens_burned: remaining,
    });
    emit!(crate::DevRevoked {
        dev: ctx.accounts.verified_dev.dev,
        by_dump: true,
    });
    Ok(())
}

#[derive(Accounts)]
pub struct SetMilestones<'info> {
    #[account(mut, address = dev_pool.dev @ DevPoolError::NotTheDev)]
    pub dev: Signer<'info>,

    #[account(seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(
        init,
        payer = dev,
        space = MilestonePlan::SPACE,
        seeds = [b"milestones", dev_pool.key().as_ref()],
        bump,
    )]
    pub milestone_plan: Account<'info, MilestonePlan>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AttestMilestone<'info> {
    pub verifier: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = verifier @ DevPoolError::NotVerifier)]
    pub config: Account<'info, Config>,

    #[account(seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"milestones", dev_pool.key().as_ref()], bump = milestone_plan.bump)]
    pub milestone_plan: Account<'info, MilestonePlan>,
}

#[derive(Accounts)]
pub struct ExpireMilestones<'info> {
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"milestones", dev_pool.key().as_ref()], bump = milestone_plan.bump)]
    pub milestone_plan: Account<'info, MilestonePlan>,
}

#[derive(Accounts)]
pub struct PushHolderShare<'info> {
    /// Pays the receipt rent; gets nothing.
    #[account(mut)]
    pub payer: Signer<'info>,

    /// The wallet in the merkle leaf; receives the share without signing.
    #[account(mut, constraint = holder.key() != dev_pool.dev @ DevPoolError::DevCannotClaimHolderShare)]
    pub holder: SystemAccount<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    #[account(
        init_if_needed,
        payer = payer,
        space = HolderReceipt::SPACE,
        seeds = [b"holder-receipt", dev_pool.key().as_ref(), holder.key().as_ref()],
        bump,
    )]
    pub receipt: Account<'info, HolderReceipt>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ReportDump<'info> {
    #[account(mut, constraint = reporter.key() != dev_pool.dev @ DevPoolError::DevCannotClaimHolderShare)]
    pub reporter: Signer<'info>,

    #[account(seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(
        init,
        payer = reporter,
        space = DumpReport::SPACE,
        seeds = [b"dump-report", dev_pool.key().as_ref()],
        bump,
    )]
    pub report: Account<'info, DumpReport>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ConfirmDump<'info> {
    pub verifier: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = verifier @ DevPoolError::NotVerifier)]
    pub config: Account<'info, Config>,

    #[account(seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dump-report", dev_pool.key().as_ref()], bump = report.bump)]
    pub report: Account<'info, DumpReport>,
}

#[derive(Accounts)]
pub struct RejectDump<'info> {
    /// The verifier (filed reports) or the admin (filed or confirmed).
    pub authority: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump)]
    pub config: Account<'info, Config>,

    #[account(seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(
        mut,
        close = reporter,
        seeds = [b"dump-report", dev_pool.key().as_ref()],
        bump = report.bump,
    )]
    pub report: Account<'info, DumpReport>,

    /// CHECK: receives the report's rent; must be who filed it.
    #[account(mut, address = report.reporter @ DevPoolError::WrongReporter)]
    pub reporter: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct ExecuteDump<'info> {
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    #[account(mut, address = dev_pool.escrow @ DevPoolError::WrongEscrow)]
    pub escrow: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut, address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut, seeds = [b"verified", dev_pool.dev.as_ref()], bump = verified_dev.bump)]
    pub verified_dev: Account<'info, VerifiedDev>,

    /// CHECK: the plan PDA; may be empty when the dev never set one.
    #[account(seeds = [b"milestones", dev_pool.key().as_ref()], bump)]
    pub milestone_plan: UncheckedAccount<'info>,

    #[account(mut, seeds = [b"dump-report", dev_pool.key().as_ref()], bump = report.bump)]
    pub report: Account<'info, DumpReport>,

    /// CHECK: receives the bounty; must be who filed the report.
    #[account(mut, address = report.reporter @ DevPoolError::WrongReporter)]
    pub reporter: UncheckedAccount<'info>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[event]
pub struct MilestonesSet {
    pub mint: Pubkey,
    pub count: u8,
    pub gated_bps: u16,
    pub deadline: i64,
    pub plan_hash: [u8; 32],
}

#[event]
pub struct MilestoneAttested {
    pub mint: Pubkey,
    pub index: u8,
    pub attested: u8,
    pub count: u8,
    pub evidence_hash: [u8; 32],
}

#[event]
pub struct MilestonesExpired {
    pub mint: Pubkey,
    pub attested: u8,
    pub count: u8,
    pub credited: u64,
    pub credited_total: u64,
}

#[event]
pub struct DumpReported {
    pub mint: Pubkey,
    pub reporter: Pubkey,
    pub evidence_hash: [u8; 32],
}

#[event]
pub struct DumpConfirmed {
    pub mint: Pubkey,
    pub bounty_bps: u16,
    pub executable_at: i64,
}

#[event]
pub struct DumpRejected {
    pub mint: Pubkey,
    pub by: Pubkey,
}

#[event]
pub struct DumpExecuted {
    pub mint: Pubkey,
    pub reporter: Pubkey,
    pub bounty: u64,
    pub to_holders: u64,
    pub tokens_burned: u64,
}
