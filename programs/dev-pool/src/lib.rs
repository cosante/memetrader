//! Anti-rug Dev Pool (MEME-DEVPOOL, `plans/memetrader.md` item 8).
//!
//! Every buy on a mint can route a small fee into this pool's vault PDA.
//! The dev's share streams out linearly over a vesting window set at
//! `initialize_pool`. If the dev's own token balance drops below the
//! amount they committed to hold at launch (minus an allowed sell
//! tolerance), anyone can crank `check_dump`, which permanently
//! forfeits every lamport that had not yet vested to a holder-claimable
//! pool, pro-rata by live token balance. There is no admin/upgrade-
//! authority instruction anywhere in this program that can move a
//! lamport out of the vault — the only two paths out are `claim` (the
//! recorded `dev` pubkey only, capped by the vesting math) and
//! `claim_holder_share` (any token holder, capped by their own balance
//! share of the forfeited pool). See `README.md` for the full design
//! and its one documented limitation (no balance snapshot on holder
//! claims — see that file's "What this is not" section).
#![allow(unexpected_cfgs)]
// anchor_lang::prelude's own generated cfgs
// anchor-lang 0.31.3's own `#[program]` macro expansion calls its
// deprecated `AccountInfo::realloc` internally (not anything this
// program's own code calls) — a known upstream warning, tracked
// against a future anchor-lang bump, not a code issue here.
#![allow(deprecated)]

use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount};

declare_id!("Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7");

/// Basis-points denominator used throughout this program.
const BPS_DENOMINATOR: u64 = 10_000;

#[program]
pub mod dev_pool {
    use super::*;

    /// Opens the pool for `mint`. Records the dev's current token
    /// balance as the "committed lock amount" — the floor their live
    /// balance must stay above (minus `allowed_sell_bps` tolerance) for
    /// the pool to keep vesting. Callable once per mint (the PDA `init`
    /// constraint enforces this); there is no re-initialize or
    /// admin-override instruction.
    pub fn initialize_pool(
        ctx: Context<InitializePool>,
        vesting_duration_secs: i64,
        allowed_sell_bps: u16,
    ) -> Result<()> {
        require!(
            vesting_duration_secs > 0,
            DevPoolError::InvalidVestingDuration
        );
        require!(
            allowed_sell_bps <= BPS_DENOMINATOR as u16,
            DevPoolError::InvalidBps
        );

        let dev_balance = ctx.accounts.dev_token_account.amount;
        require!(dev_balance > 0, DevPoolError::NoCommittedBalance);

        let pool = &mut ctx.accounts.dev_pool;
        pool.mint = ctx.accounts.mint.key();
        pool.dev = ctx.accounts.dev.key();
        pool.vault_bump = ctx.bumps.vault;
        pool.bump = ctx.bumps.dev_pool;
        pool.vesting_start = Clock::get()?.unix_timestamp;
        pool.vesting_duration_secs = vesting_duration_secs;
        pool.committed_lock_amount = dev_balance;
        pool.allowed_sell_bps = allowed_sell_bps;
        pool.total_deposited = 0;
        pool.claimed_lamports = 0;
        pool.forfeited = false;
        pool.forfeited_at = 0;
        pool.holder_pool_lamports = 0;

        emit!(PoolInitialized {
            mint: pool.mint,
            dev: pool.dev,
            committed_lock_amount: pool.committed_lock_amount,
            vesting_duration_secs: pool.vesting_duration_secs,
            allowed_sell_bps: pool.allowed_sell_bps,
        });
        Ok(())
    }

    /// Routes a buy fee into the vault. Permissionless — the launch/
    /// router path (`crates/launch` off-chain) calls this once per buy
    /// with its own fee-cap math already applied; this program just
    /// records and escrows what it is sent. Once the pool is forfeited,
    /// every lamport deposited from then on goes straight into the
    /// holder pool instead of the dev's vesting bucket — forfeiture is
    /// terminal, matching the "revocation on rug is automatic and
    /// permanent" guardrail in `plans/memetrader.md`.
    pub fn deposit_fee(ctx: Context<DepositFee>, amount: u64) -> Result<()> {
        require!(amount > 0, DevPoolError::ZeroAmount);

        anchor_lang::system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.payer.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                },
            ),
            amount,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        if pool.forfeited {
            pool.holder_pool_lamports = pool.holder_pool_lamports.saturating_add(amount);
        } else {
            pool.total_deposited = pool.total_deposited.saturating_add(amount);
        }

        emit!(FeeDeposited {
            mint: pool.mint,
            amount,
            to_holder_pool: pool.forfeited,
        });
        Ok(())
    }

    /// The dev claims whatever has vested so far and has not yet been
    /// claimed. If the pool was forfeited, the vesting clock is frozen
    /// at the forfeiture timestamp — the dev still receives everything
    /// that had genuinely vested *before* the dump, just nothing after.
    pub fn claim(ctx: Context<Claim>) -> Result<()> {
        let pool = &mut ctx.accounts.dev_pool;
        let now = Clock::get()?.unix_timestamp;
        let effective_now = if pool.forfeited {
            pool.forfeited_at
        } else {
            now
        };

        let vested_total = vested_amount(
            pool.total_deposited,
            pool.vesting_start,
            pool.vesting_duration_secs,
            effective_now,
        );
        let claimable = vested_total.saturating_sub(pool.claimed_lamports);
        require!(claimable > 0, DevPoolError::NothingVestedYet);

        let vault_lamports = ctx.accounts.vault.lamports();
        let payout = claimable.min(vault_lamports);
        require!(payout > 0, DevPoolError::VaultEmpty);

        let mint = pool.mint;
        let vault_bump = pool.vault_bump;
        transfer_from_vault(
            &ctx.accounts.vault.to_account_info(),
            &ctx.accounts.dev.to_account_info(),
            &ctx.accounts.system_program.to_account_info(),
            payout,
            mint,
            vault_bump,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        pool.claimed_lamports = pool.claimed_lamports.saturating_add(payout);

        emit!(DevClaimed {
            mint: pool.mint,
            amount: payout
        });
        Ok(())
    }

    /// Permissionless crank. Reads the dev's live token balance; if it
    /// has fallen below `committed_lock_amount * (1 - allowed_sell_bps)`,
    /// permanently forfeits every lamport that has not yet vested into
    /// the holder-claimable pool. A no-op (not an error) if the dev is
    /// still above the floor, so a crank bot can call this on a timer
    /// without needing to pre-check state.
    pub fn check_dump(ctx: Context<CheckDump>) -> Result<()> {
        let pool = &mut ctx.accounts.dev_pool;
        require!(!pool.forfeited, DevPoolError::AlreadyForfeited);

        let balance = ctx.accounts.dev_token_account.amount;
        let floor = floor_balance(pool.committed_lock_amount, pool.allowed_sell_bps);

        if balance >= floor {
            emit!(DumpCheckPassed {
                mint: pool.mint,
                balance,
                floor
            });
            return Ok(());
        }

        let now = Clock::get()?.unix_timestamp;
        let vested_now = vested_amount(
            pool.total_deposited,
            pool.vesting_start,
            pool.vesting_duration_secs,
            now,
        );
        let unvested = pool.total_deposited.saturating_sub(vested_now);

        pool.forfeited = true;
        pool.forfeited_at = now;
        pool.holder_pool_lamports = pool.holder_pool_lamports.saturating_add(unvested);

        emit!(PoolForfeited {
            mint: pool.mint,
            dev_balance: balance,
            floor,
            forfeited_unvested: unvested,
        });
        Ok(())
    }

    /// Any current token holder claims their pro-rata share of the
    /// holder-claimable pool, sized by their live balance over the
    /// mint's live total supply. Documented limitation (no balance
    /// snapshot, see `README.md`): a holder who claims first locks in
    /// their share at the live supply/pool size at that moment; later
    /// claimants split what remains. Acceptable for a crank-based v1 —
    /// the alternative (a full historical snapshot) needs infra this
    /// program does not have.
    pub fn claim_holder_share(ctx: Context<ClaimHolderShare>) -> Result<()> {
        let pool = &ctx.accounts.dev_pool;
        require!(pool.holder_pool_lamports > 0, DevPoolError::HolderPoolEmpty);

        let holder_balance = ctx.accounts.holder_token_account.amount;
        require!(holder_balance > 0, DevPoolError::NotAHolder);

        let total_supply = ctx.accounts.mint.supply;
        require!(total_supply > 0, DevPoolError::ZeroSupply);

        let share = (pool.holder_pool_lamports as u128)
            .checked_mul(holder_balance as u128)
            .ok_or(DevPoolError::MathOverflow)?
            .checked_div(total_supply as u128)
            .ok_or(DevPoolError::MathOverflow)?;
        let share = u64::try_from(share).map_err(|_| DevPoolError::MathOverflow)?;
        require!(share > 0, DevPoolError::ShareTooSmall);

        let vault_lamports = ctx.accounts.vault.lamports();
        let payout = share.min(vault_lamports).min(pool.holder_pool_lamports);
        require!(payout > 0, DevPoolError::VaultEmpty);

        let mint = pool.mint;
        let vault_bump = pool.vault_bump;
        transfer_from_vault(
            &ctx.accounts.vault.to_account_info(),
            &ctx.accounts.holder.to_account_info(),
            &ctx.accounts.system_program.to_account_info(),
            payout,
            mint,
            vault_bump,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        pool.holder_pool_lamports = pool.holder_pool_lamports.saturating_sub(payout);

        emit!(HolderClaimed {
            mint,
            holder: ctx.accounts.holder.key(),
            amount: payout
        });
        Ok(())
    }
}

/// Linear vesting: `total * clamp(elapsed, 0, duration) / duration`.
/// Pure, deterministic, u128 intermediate math to avoid overflow —
/// unit-tested directly in `#[cfg(test)]` below.
fn vested_amount(total_deposited: u64, vesting_start: i64, duration_secs: i64, now: i64) -> u64 {
    if duration_secs <= 0 {
        return total_deposited;
    }
    let elapsed = (now - vesting_start).clamp(0, duration_secs) as u64;
    let vested = (total_deposited as u128) * (elapsed as u128) / (duration_secs as u128);
    vested.min(total_deposited as u128) as u64
}

/// The dev's live token balance must stay at or above this floor —
/// `committed_lock_amount * (1 - allowed_sell_bps)` — for the pool to
/// keep vesting.
fn floor_balance(committed_lock_amount: u64, allowed_sell_bps: u16) -> u64 {
    let keep_bps = (BPS_DENOMINATOR as u128).saturating_sub(allowed_sell_bps as u128);
    ((committed_lock_amount as u128) * keep_bps / (BPS_DENOMINATOR as u128)) as u64
}

/// Moves `amount` lamports out of the vault PDA via a signed System
/// Program transfer (`invoke_signed`). The vault is a bare, no-data PDA
/// owned by the System Program, never by this program, so the runtime
/// will not allow a direct lamport-mutation debit here (that path only
/// works for accounts owned by the currently-executing program); a
/// signed System `transfer` is the correct, auditable way to debit a
/// System-owned PDA, and it is the only path out of the vault this
/// program exposes anywhere — see the module doc comment's "no admin
/// drain" guarantee.
fn transfer_from_vault<'info>(
    vault: &AccountInfo<'info>,
    to: &AccountInfo<'info>,
    system_program: &AccountInfo<'info>,
    amount: u64,
    mint: Pubkey,
    vault_bump: u8,
) -> Result<()> {
    let seeds: &[&[u8]] = &[b"dev-pool-vault", mint.as_ref(), &[vault_bump]];
    anchor_lang::system_program::transfer(
        CpiContext::new_with_signer(
            system_program.clone(),
            anchor_lang::system_program::Transfer {
                from: vault.clone(),
                to: to.clone(),
            },
            &[seeds],
        ),
        amount,
    )
}

#[derive(Accounts)]
pub struct InitializePool<'info> {
    #[account(mut)]
    pub dev: Signer<'info>,

    pub mint: InterfaceAccount<'info, Mint>,

    #[account(
        constraint = dev_token_account.mint == mint.key() @ DevPoolError::MintMismatch,
        constraint = dev_token_account.owner == dev.key() @ DevPoolError::NotDevOwned,
    )]
    pub dev_token_account: InterfaceAccount<'info, TokenAccount>,

    #[account(
        init,
        payer = dev,
        space = DevPool::SPACE,
        seeds = [b"dev-pool", mint.key().as_ref()],
        bump,
    )]
    pub dev_pool: Account<'info, DevPool>,

    /// Bare, no-data PDA owned by the System Program — see
    /// `transfer_from_vault`'s doc comment. `SystemAccount` makes Anchor
    /// itself check `owner == system_program::ID`, which also holds for
    /// this address's very first use (a never-before-seen account is
    /// presented to the program with owner = System Program).
    #[account(mut, seeds = [b"dev-pool-vault", mint.key().as_ref()], bump)]
    pub vault: SystemAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct DepositFee<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    /// Bare System-owned PDA vault, see `transfer_from_vault`.
    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Claim<'info> {
    #[account(mut, address = dev_pool.dev @ DevPoolError::NotTheDev)]
    pub dev: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    /// Bare System-owned PDA vault, see `transfer_from_vault`.
    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CheckDump<'info> {
    /// Anyone may crank this check — permissionless by design.
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(
        constraint = dev_token_account.mint == dev_pool.mint @ DevPoolError::MintMismatch,
        constraint = dev_token_account.owner == dev_pool.dev @ DevPoolError::NotDevOwned,
    )]
    pub dev_token_account: InterfaceAccount<'info, TokenAccount>,
}

#[derive(Accounts)]
pub struct ClaimHolderShare<'info> {
    #[account(mut)]
    pub holder: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    /// Bare System-owned PDA vault, see `transfer_from_vault`.
    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    #[account(address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub mint: InterfaceAccount<'info, Mint>,

    #[account(
        constraint = holder_token_account.mint == dev_pool.mint @ DevPoolError::MintMismatch,
        constraint = holder_token_account.owner == holder.key() @ DevPoolError::NotHolderOwned,
    )]
    pub holder_token_account: InterfaceAccount<'info, TokenAccount>,

    pub system_program: Program<'info, System>,
}

#[account]
pub struct DevPool {
    pub mint: Pubkey,
    pub dev: Pubkey,
    pub bump: u8,
    pub vault_bump: u8,
    pub vesting_start: i64,
    pub vesting_duration_secs: i64,
    pub committed_lock_amount: u64,
    pub allowed_sell_bps: u16,
    pub total_deposited: u64,
    pub claimed_lamports: u64,
    pub forfeited: bool,
    pub forfeited_at: i64,
    pub holder_pool_lamports: u64,
}

impl DevPool {
    pub const SPACE: usize = 8 // discriminator
        + 32 // mint
        + 32 // dev
        + 1  // bump
        + 1  // vault_bump
        + 8  // vesting_start
        + 8  // vesting_duration_secs
        + 8  // committed_lock_amount
        + 2  // allowed_sell_bps
        + 8  // total_deposited
        + 8  // claimed_lamports
        + 1  // forfeited
        + 8  // forfeited_at
        + 8; // holder_pool_lamports
}

#[event]
pub struct PoolInitialized {
    pub mint: Pubkey,
    pub dev: Pubkey,
    pub committed_lock_amount: u64,
    pub vesting_duration_secs: i64,
    pub allowed_sell_bps: u16,
}

#[event]
pub struct FeeDeposited {
    pub mint: Pubkey,
    pub amount: u64,
    pub to_holder_pool: bool,
}

#[event]
pub struct DevClaimed {
    pub mint: Pubkey,
    pub amount: u64,
}

#[event]
pub struct DumpCheckPassed {
    pub mint: Pubkey,
    pub balance: u64,
    pub floor: u64,
}

#[event]
pub struct PoolForfeited {
    pub mint: Pubkey,
    pub dev_balance: u64,
    pub floor: u64,
    pub forfeited_unvested: u64,
}

#[event]
pub struct HolderClaimed {
    pub mint: Pubkey,
    pub holder: Pubkey,
    pub amount: u64,
}

#[error_code]
pub enum DevPoolError {
    #[msg("vesting_duration_secs must be > 0")]
    InvalidVestingDuration,
    #[msg("allowed_sell_bps must be <= 10000")]
    InvalidBps,
    #[msg("dev must hold a nonzero balance to commit at initialize")]
    NoCommittedBalance,
    #[msg("deposit amount must be > 0")]
    ZeroAmount,
    #[msg("token account mint does not match the pool's mint")]
    MintMismatch,
    #[msg("token account is not owned by the recorded dev wallet")]
    NotDevOwned,
    #[msg("token account is not owned by the claiming holder")]
    NotHolderOwned,
    #[msg("signer is not the dev recorded on this pool")]
    NotTheDev,
    #[msg("nothing has vested yet / all vested amount already claimed")]
    NothingVestedYet,
    #[msg("vault has no lamports to pay out")]
    VaultEmpty,
    #[msg("pool was already forfeited")]
    AlreadyForfeited,
    #[msg("holder pool is empty")]
    HolderPoolEmpty,
    #[msg("caller holds no balance of this mint")]
    NotAHolder,
    #[msg("mint has zero supply")]
    ZeroSupply,
    #[msg("computed share rounds to zero")]
    ShareTooSmall,
    #[msg("arithmetic overflow")]
    MathOverflow,
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn vests_linearly_and_clamps_at_duration() {
        assert_eq!(vested_amount(1_000, 0, 100, 0), 0);
        assert_eq!(vested_amount(1_000, 0, 100, 50), 500);
        assert_eq!(vested_amount(1_000, 0, 100, 100), 1_000);
        assert_eq!(vested_amount(1_000, 0, 100, 1_000), 1_000); // past end, clamped
    }

    #[test]
    fn vested_amount_never_negative_before_start() {
        // `now` before `vesting_start` (clock skew / replay) clamps to 0,
        // never panics and never returns more than total_deposited.
        assert_eq!(vested_amount(1_000, 1_000, 100, 0), 0);
    }

    #[test]
    fn floor_balance_applies_tolerance() {
        assert_eq!(floor_balance(1_000, 0), 1_000); // no tolerance: must hold it all
        assert_eq!(floor_balance(1_000, 2_000), 800); // 20% tolerance
        assert_eq!(floor_balance(1_000, 10_000), 0); // 100% tolerance: anything passes
    }

    #[test]
    fn immediate_full_vest_when_duration_zero_or_negative() {
        assert_eq!(vested_amount(1_000, 0, 0, 0), 1_000);
        assert_eq!(vested_amount(1_000, 0, -5, 10), 1_000);
    }
}
