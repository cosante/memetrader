//! Parabolic launch pool (MEME-DEVPOOL v2, `plans/memetrader.md` item 8,
//! ADR `docs/adr/0001-verified-launch-pool.md`).
//!
//! Only a verified builder can open a pool for a launch: the verifier key
//! in `Config` writes a `VerifiedDev` record after the off-chain checks in
//! `crates/verified` (Superteam Earn wins, GitHub proof, past rug record).
//! A pool only opens for a fixed-supply mint (mint authority revoked) with
//! no freeze authority, so the "mint more / freeze holders" rugs are ruled
//! out before the first fee arrives.
//!
//! Every fee deposited for the launch is split: `ecosystem_bps` goes to an
//! ecosystem (Superteam) bucket that can only ever be swept to the
//! treasury recorded in the pool at launch; the rest goes to the dev,
//! vesting linearly. The dev's committed tokens move into a program-owned
//! escrow at launch: `release_tokens` hands back at most the allowed sell
//! tolerance, and the only way to take the rest is `exit_lock`, which
//! forfeits the unvested dev share (and every later fee) to holders and,
//! before vesting ends, revokes the dev's `VerifiedDev` record so they
//! cannot open another pool here. The escrow cannot be topped up and
//! drained inside one transaction the way a wallet balance could.
//!
//! No instruction lets the admin, the verifier or the upgrade authority
//! move a lamport out of a vault. The only exits are `claim` (the pool's
//! dev, capped by vesting), `claim_holder_share` (a holder, capped by
//! the verifier-posted snapshot root, tracked per wallet) and
//! `sweep_ecosystem` (permissionless, to the pool's own treasury only).
//! The verifier can post a holder root but the program caps its total at
//! what the pool actually credited to holders, and a root is claimable only
//! after a 24h dispute window in which the admin key can veto it.
#![allow(unexpected_cfgs)]
// anchor-lang 0.31.3's own `#[program]` expansion calls its deprecated
// `AccountInfo::realloc`; upstream warning, not this program's code.
#![allow(deprecated)]

use anchor_lang::prelude::*;
use anchor_spl::token::Token;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface, TransferChecked};

pub mod damm_v2;
pub mod dbc;
pub mod guards;
pub mod math;
pub mod merkle;
pub mod pump_fun;
pub mod state;

#[cfg(test)]
mod contract_tests;

use math::{floor_balance, split_fee, MAX_ECOSYSTEM_BPS};
use state::{Config, DevPool, HolderReceipt, TreasuryRegistration, VerifiedDev};
pub use guards::*;

declare_id!("Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7");

#[program]
pub mod dev_pool {
    use super::*;

    /// One-time setup, only by the program's upgrade authority.
    pub fn init_config(
        ctx: Context<InitConfig>,
        verifier: Pubkey,
        ecosystem_treasury: Pubkey,
        ecosystem_bps: u16,
        min_verified_score: u16,
    ) -> Result<()> {
        require!(
            ecosystem_bps <= MAX_ECOSYSTEM_BPS,
            DevPoolError::EcosystemBpsTooHigh
        );
        let config = &mut ctx.accounts.config;
        config.admin = ctx.accounts.admin.key();
        config.verifier = verifier;
        config.ecosystem_treasury = ecosystem_treasury;
        config.ecosystem_bps = ecosystem_bps;
        config.min_verified_score = min_verified_score;
        config.bump = ctx.bumps.config;
        let reg = &mut ctx.accounts.treasury_registration;
        reg.treasury = ecosystem_treasury;
        reg.active = true;
        reg.bump = ctx.bumps.treasury_registration;
        emit!(ConfigUpdated {
            admin: config.admin,
            verifier,
            ecosystem_treasury,
            ecosystem_bps,
            min_verified_score,
        });
        Ok(())
    }

    /// Admin changes settings for future launches. Existing pools keep the
    /// split and treasury they were opened with. Also (re)registers the
    /// new `ecosystem_treasury` (see `register_treasury`), so the program
    /// default is always a launchable treasury without a separate call.
    pub fn update_config(
        ctx: Context<UpdateConfig>,
        new_admin: Pubkey,
        verifier: Pubkey,
        ecosystem_treasury: Pubkey,
        ecosystem_bps: u16,
        min_verified_score: u16,
    ) -> Result<()> {
        require!(
            ecosystem_bps <= MAX_ECOSYSTEM_BPS,
            DevPoolError::EcosystemBpsTooHigh
        );
        let config = &mut ctx.accounts.config;
        config.admin = new_admin;
        config.verifier = verifier;
        config.ecosystem_treasury = ecosystem_treasury;
        config.ecosystem_bps = ecosystem_bps;
        config.min_verified_score = min_verified_score;
        let reg = &mut ctx.accounts.treasury_registration;
        reg.treasury = ecosystem_treasury;
        reg.active = true;
        reg.bump = ctx.bumps.treasury_registration;
        emit!(ConfigUpdated {
            admin: new_admin,
            verifier,
            ecosystem_treasury,
            ecosystem_bps,
            min_verified_score,
        });
        Ok(())
    }

    /// Admin-only: approves (or revokes) one more ecosystem-share
    /// destination beyond the program default set by `init_config`/
    /// `update_config` — in practice a Superteam chapter's `pool_wallet`
    /// (`parabolic_index::chapters::register`, off-chain). `initialize_pool`
    /// refuses any `ecosystem_treasury` that is not an active registration
    /// here, so a dev (or a buggy client) can never route the ecosystem
    /// share to an address the operator never approved.
    pub fn register_treasury(
        ctx: Context<RegisterTreasury>,
        treasury: Pubkey,
        active: bool,
    ) -> Result<()> {
        let reg = &mut ctx.accounts.treasury_registration;
        reg.treasury = treasury;
        reg.active = active;
        reg.bump = ctx.bumps.treasury_registration;
        emit!(TreasuryRegistered {
            treasury,
            active,
            by: ctx.accounts.admin.key(),
        });
        Ok(())
    }

    /// The verifier records (or renews) a builder after the off-chain
    /// checks. Clears an earlier revocation only through this explicit act.
    pub fn verify_dev(
        ctx: Context<VerifyDev>,
        score: u16,
        expires_at: i64,
        evidence_hash: [u8; 32],
    ) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        require!(expires_at > now, DevPoolError::VerificationExpired);
        let record = &mut ctx.accounts.verified_dev;
        record.dev = ctx.accounts.dev.key();
        record.score = score;
        record.verified_at = now;
        record.expires_at = expires_at;
        record.revoked = false;
        record.evidence_hash = evidence_hash;
        record.bump = ctx.bumps.verified_dev;
        emit!(DevVerified {
            dev: record.dev,
            score,
            expires_at,
            evidence_hash,
        });
        Ok(())
    }

    pub fn revoke_dev(ctx: Context<RevokeDev>) -> Result<()> {
        let record = &mut ctx.accounts.verified_dev;
        record.revoked = true;
        emit!(DevRevoked {
            dev: record.dev,
            by_dump: false,
        });
        Ok(())
    }

    /// Opens the pool for `mint`. The dev must be verified, the mint must
    /// be fixed-supply with no freeze authority, and the dev's current
    /// balance moves into the pool's escrow. Once per mint.
    pub fn initialize_pool(
        ctx: Context<InitializePool>,
        vesting_duration_secs: i64,
        allowed_sell_bps: u16,
    ) -> Result<()> {
        require!(
            vesting_duration_secs >= math::MIN_VESTING_SECS,
            DevPoolError::InvalidVestingDuration
        );
        require!(
            allowed_sell_bps <= math::MAX_ALLOWED_SELL_BPS,
            DevPoolError::InvalidBps
        );

        let now = Clock::get()?.unix_timestamp;
        let record = &ctx.accounts.verified_dev;
        let config = &ctx.accounts.config;
        require!(!record.revoked, DevPoolError::DevRevoked);
        require!(record.expires_at > now, DevPoolError::VerificationExpired);
        require!(
            record.score >= config.min_verified_score,
            DevPoolError::ScoreTooLow
        );

        let mint = &ctx.accounts.mint;
        // Token-2022 extensions (permanent delegate, transfer hook,
        // confidential transfer) can move or hide the committed balance.
        require!(
            *mint.to_account_info().owner == anchor_spl::token::ID,
            DevPoolError::Token2022NotSupported
        );
        require!(
            mint.mint_authority.is_none(),
            DevPoolError::MintAuthorityActive
        );
        require!(
            mint.freeze_authority.is_none(),
            DevPoolError::FreezeAuthorityActive
        );

        let dev_balance = ctx.accounts.dev_token_account.amount;
        require!(dev_balance > 0, DevPoolError::NoCommittedBalance);
        anchor_spl::token_interface::transfer_checked(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                TransferChecked {
                    from: ctx.accounts.dev_token_account.to_account_info(),
                    mint: ctx.accounts.mint.to_account_info(),
                    to: ctx.accounts.escrow.to_account_info(),
                    authority: ctx.accounts.dev.to_account_info(),
                },
            ),
            dev_balance,
            ctx.accounts.mint.decimals,
        )?;

        let reserve = Rent::get()?.minimum_balance(0);
        anchor_lang::system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.dev.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                },
            ),
            reserve,
        )?;

        // `treasury_registration`'s seeds/constraint already proved this is
        // an admin-approved destination (the program default or a chapter's
        // `pool_wallet`); `ecosystem_bps` stays config-wide, only the
        // destination is chosen per launch.
        let ecosystem_treasury = ctx.accounts.ecosystem_treasury.key();
        let ecosystem_bps = config.ecosystem_bps;
        let mint_key = mint.key();
        let pool = &mut ctx.accounts.dev_pool;
        pool.mint = mint_key;
        pool.dev = ctx.accounts.dev.key();
        pool.vault_bump = ctx.bumps.vault;
        pool.bump = ctx.bumps.dev_pool;
        pool.vesting_start = now;
        pool.vesting_duration_secs = vesting_duration_secs;
        pool.committed_lock_amount = dev_balance;
        pool.allowed_sell_bps = allowed_sell_bps;
        pool.total_deposited = 0;
        pool.claimed_lamports = 0;
        pool.forfeited = false;
        pool.forfeited_at = 0;
        pool.holder_pool_lamports = 0;
        pool.holder_pool_total = 0;
        pool.ecosystem_treasury = ecosystem_treasury;
        pool.ecosystem_bps = ecosystem_bps;
        pool.ecosystem_accrued = 0;
        pool.ecosystem_swept = 0;
        pool.vault_reserve = reserve;
        pool.escrow = ctx.accounts.escrow.key();
        pool.released_tokens = 0;
        pool.clear_pending_root();
        pool.holder_root = [0; 32];
        pool.holder_root_total = 0;
        pool.holder_root_seq = 0;
        pool.dbc_pool = Pubkey::default();

        emit!(PoolInitialized {
            mint: pool.mint,
            dev: pool.dev,
            committed_lock_amount: pool.committed_lock_amount,
            vesting_duration_secs,
            allowed_sell_bps,
            ecosystem_treasury,
            ecosystem_bps,
        });
        Ok(())
    }

    /// Routes a fee into the vault and splits it: ecosystem share first,
    /// the rest to the dev's vesting bucket (or to holders once forfeited).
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
        credit_fee(pool, amount)?;
        Ok(())
    }

    /// Records the Meteora DBC pool for this launch. Permissionless: it
    /// only succeeds if the DBC pool is for this mint and its creator role
    /// is already held by this program's `dbc-creator` PDA.
    pub fn attach_dbc_pool(ctx: Context<AttachDbcPool>) -> Result<()> {
        let view = dbc::read_pool(&ctx.accounts.dbc_pool).ok_or(DevPoolError::NotADbcPool)?;
        let pool = &mut ctx.accounts.dev_pool;
        require!(
            pool.dbc_pool == Pubkey::default(),
            DevPoolError::DbcPoolAlreadyAttached
        );
        require!(view.base_mint == pool.mint, DevPoolError::MintMismatch);
        require!(
            view.creator == ctx.accounts.creator_authority.key(),
            DevPoolError::DbcCreatorNotHeld
        );
        pool.dbc_pool = ctx.accounts.dbc_pool.key();
        emit!(DbcPoolAttached {
            mint: pool.mint,
            dbc_pool: pool.dbc_pool,
        });
        Ok(())
    }

    /// Permissionless crank: claims the DBC creator trading fee (quote =
    /// SOL) as the `dbc-creator` PDA, unwraps it into the vault and splits
    /// it exactly like `deposit_fee`. The cranker gets back the rent of
    /// the temporary WSOL account it funded; it cannot take any fee.
    pub fn harvest_dbc_fees(ctx: Context<HarvestDbcFees>) -> Result<()> {
        let view = dbc::read_pool(&ctx.accounts.dbc_pool).ok_or(DevPoolError::NotADbcPool)?;
        require!(
            view.base_vault == ctx.accounts.base_vault.key(),
            DevPoolError::DbcAccountMismatch
        );
        require!(
            view.quote_vault == ctx.accounts.quote_vault.key(),
            DevPoolError::DbcAccountMismatch
        );
        require!(
            ctx.accounts.dbc_pool_authority.key() == dbc::pool_authority(),
            DevPoolError::DbcAccountMismatch
        );
        require!(
            ctx.accounts.dbc_event_authority.key() == dbc::event_authority(),
            DevPoolError::DbcAccountMismatch
        );

        let mint = ctx.accounts.dev_pool.mint;
        let creator_bump = ctx.bumps.creator_authority;
        let creator_seeds: &[&[u8]] = &[dbc::CREATOR_SEED, mint.as_ref(), &[creator_bump]];
        let before = ctx.accounts.creator_quote_account.amount;
        let held_before = ctx.accounts.creator_authority.lamports();

        let accounts = dbc::ClaimCreatorFeeAccounts {
            pool_authority: ctx.accounts.dbc_pool_authority.key(),
            pool: ctx.accounts.dbc_pool.key(),
            token_a_account: ctx.accounts.creator_base_account.key(),
            token_b_account: ctx.accounts.creator_quote_account.key(),
            base_vault: ctx.accounts.base_vault.key(),
            quote_vault: ctx.accounts.quote_vault.key(),
            base_mint: ctx.accounts.base_mint.key(),
            quote_mint: ctx.accounts.quote_mint.key(),
            creator: ctx.accounts.creator_authority.key(),
            token_base_program: ctx.accounts.token_base_program.key(),
            token_quote_program: ctx.accounts.token_quote_program.key(),
            event_authority: ctx.accounts.dbc_event_authority.key(),
        };
        // Base-token creator fees are left in DBC (max 0): only SOL is
        // routed, so the dev never receives a dumpable token stream here.
        let ix = dbc::claim_creator_trading_fee_ix(&accounts, 0, u64::MAX);
        anchor_lang::solana_program::program::invoke_signed(
            &ix,
            &[
                ctx.accounts.dbc_pool_authority.to_account_info(),
                ctx.accounts.dbc_pool.to_account_info(),
                ctx.accounts.creator_base_account.to_account_info(),
                ctx.accounts.creator_quote_account.to_account_info(),
                ctx.accounts.base_vault.to_account_info(),
                ctx.accounts.quote_vault.to_account_info(),
                ctx.accounts.base_mint.to_account_info(),
                ctx.accounts.quote_mint.to_account_info(),
                ctx.accounts.creator_authority.to_account_info(),
                ctx.accounts.token_base_program.to_account_info(),
                ctx.accounts.token_quote_program.to_account_info(),
                ctx.accounts.dbc_event_authority.to_account_info(),
                ctx.accounts.dbc_program.to_account_info(),
            ],
            &[creator_seeds],
        )?;

        let claimed = settle_wsol_harvest(
            &mut ctx.accounts.creator_quote_account,
            before,
            held_before,
            &ctx.accounts.creator_authority,
            &ctx.accounts.vault,
            &ctx.accounts.cranker,
            &ctx.accounts.token_quote_program,
            &ctx.accounts.system_program,
            creator_seeds,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        credit_fee(pool, claimed)?;
        emit!(DbcFeesHarvested {
            mint,
            amount: claimed
        });
        Ok(())
    }

    /// The dev claims what has vested and not yet been claimed. After a
    /// forfeit the clock is frozen at the forfeit time.
    pub fn claim(ctx: Context<Claim>) -> Result<()> {
        let pool = &ctx.accounts.dev_pool;
        let now = Clock::get()?.unix_timestamp;
        let effective_now = if pool.forfeited {
            pool.forfeited_at
        } else {
            now
        };
        let plan = guards::load_plan(&ctx.accounts.milestone_plan, &pool.key())?;
        let vested = guards::dev_vested(pool, plan.as_ref(), effective_now);
        let claimable = vested.saturating_sub(pool.claimed_lamports);
        require!(claimable > 0, DevPoolError::NothingVestedYet);

        let payout = claimable.min(spendable(&ctx.accounts.vault, pool));
        require!(payout > 0, DevPoolError::VaultEmpty);
        pay_from_vault(
            &ctx.accounts.vault,
            &ctx.accounts.dev.to_account_info(),
            &ctx.accounts.system_program,
            pool,
            payout,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        pool.claimed_lamports = pool.claimed_lamports.saturating_add(payout);
        emit!(DevClaimed {
            mint: pool.mint,
            amount: payout,
        });
        Ok(())
    }

    /// The dev takes back up to the sell tolerance (`allowed_sell_bps` of
    /// the committed amount) from the escrow, in one or more releases.
    pub fn release_tokens(ctx: Context<ReleaseTokens>, amount: u64) -> Result<()> {
        require!(amount > 0, DevPoolError::NothingToRelease);
        let pool = &ctx.accounts.dev_pool;
        let allowance = pool
            .committed_lock_amount
            .saturating_sub(floor_balance(pool.committed_lock_amount, pool.allowed_sell_bps));
        let left = allowance.saturating_sub(pool.released_tokens);
        require!(amount <= left, DevPoolError::SellAllowanceExceeded);
        release_from_escrow(
            &ctx.accounts.escrow,
            &ctx.accounts.destination,
            &ctx.accounts.mint,
            pool,
            &ctx.accounts.token_program,
            amount,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        pool.released_tokens = pool
            .released_tokens
            .checked_add(amount)
            .ok_or(DevPoolError::MathOverflow)?;
        emit!(TokensReleased {
            mint: pool.mint,
            amount,
            released_total: pool.released_tokens,
        });
        Ok(())
    }

    /// The dev takes the whole escrow back. The pool is forfeited: the
    /// unvested dev share and every later fee go to holders. Before vesting
    /// ends this is a dump, so the dev's verification is revoked too.
    pub fn exit_lock(ctx: Context<ExitLock>) -> Result<()> {
        let pool = &ctx.accounts.dev_pool;
        require!(!pool.forfeited, DevPoolError::AlreadyForfeited);
        let remaining = pool
            .committed_lock_amount
            .saturating_sub(pool.released_tokens);
        require!(remaining > 0, DevPoolError::NothingToRelease);
        release_from_escrow(
            &ctx.accounts.escrow,
            &ctx.accounts.destination,
            &ctx.accounts.mint,
            pool,
            &ctx.accounts.token_program,
            remaining,
        )?;

        let now = Clock::get()?.unix_timestamp;
        let plan = guards::load_plan(&ctx.accounts.milestone_plan, &ctx.accounts.dev_pool.key())?;
        let pool = &mut ctx.accounts.dev_pool;
        let early = now < pool.vesting_start.saturating_add(pool.vesting_duration_secs);
        pool.released_tokens = pool.committed_lock_amount;
        let unvested = guards::forfeit(pool, plan.as_ref(), now);
        credit_holders(pool, unvested)?;
        emit!(PoolForfeited {
            mint: pool.mint,
            tokens_released: remaining,
            forfeited_unvested: unvested,
            early,
        });

        if early {
            let record = &mut ctx.accounts.verified_dev;
            record.revoked = true;
            emit!(DevRevoked {
                dev: record.dev,
                by_dump: true,
            });
        }
        Ok(())
    }

    /// Permissionless crank for a graduated launch: claims the DAMM v2
    /// position fee of the creator LP position whose NFT the `dbc-creator`
    /// PDA holds, routes the SOL side like `harvest_dbc_fees`. Base-token
    /// fees land in the PDA's base account and stay there (locked supply).
    pub fn harvest_damm_v2_fees(ctx: Context<HarvestDammV2Fees>) -> Result<()> {
        let pool_view =
            damm_v2::read_pool(&ctx.accounts.damm_pool).ok_or(DevPoolError::NotADammPool)?;
        let position =
            damm_v2::read_position(&ctx.accounts.position).ok_or(DevPoolError::NotADammPool)?;
        let mint = ctx.accounts.dev_pool.mint;
        require!(pool_view.token_a_mint == mint, DevPoolError::MintMismatch);
        require!(
            pool_view.token_b_mint == dbc::NATIVE_MINT,
            DevPoolError::QuoteNotSol
        );
        require!(
            position.pool == ctx.accounts.damm_pool.key(),
            DevPoolError::DammAccountMismatch
        );
        require!(
            pool_view.token_a_vault == ctx.accounts.token_a_vault.key()
                && pool_view.token_b_vault == ctx.accounts.token_b_vault.key(),
            DevPoolError::DammAccountMismatch
        );
        let nft = &ctx.accounts.position_nft_account;
        require!(
            nft.mint == position.nft_mint
                && nft.owner == ctx.accounts.creator_authority.key()
                && nft.amount == 1,
            DevPoolError::DammPositionNotHeld
        );
        require!(
            ctx.accounts.damm_event_authority.key() == damm_v2::event_authority(),
            DevPoolError::DammAccountMismatch
        );

        let creator_bump = ctx.bumps.creator_authority;
        let creator_seeds: &[&[u8]] = &[dbc::CREATOR_SEED, mint.as_ref(), &[creator_bump]];
        let before = ctx.accounts.creator_quote_account.amount;
        let held_before = ctx.accounts.creator_authority.lamports();
        let ix = damm_v2::claim_position_fee_ix(&damm_v2::ClaimPositionFeeAccounts {
            pool: ctx.accounts.damm_pool.key(),
            position: ctx.accounts.position.key(),
            token_a_account: ctx.accounts.creator_base_account.key(),
            token_b_account: ctx.accounts.creator_quote_account.key(),
            token_a_vault: ctx.accounts.token_a_vault.key(),
            token_b_vault: ctx.accounts.token_b_vault.key(),
            token_a_mint: ctx.accounts.base_mint.key(),
            token_b_mint: ctx.accounts.quote_mint.key(),
            position_nft_account: nft.key(),
            signer: ctx.accounts.creator_authority.key(),
            token_a_program: ctx.accounts.token_base_program.key(),
            token_b_program: ctx.accounts.token_quote_program.key(),
            event_authority: ctx.accounts.damm_event_authority.key(),
        });
        anchor_lang::solana_program::program::invoke_signed(
            &ix,
            &[
                ctx.accounts.damm_pool_authority.to_account_info(),
                ctx.accounts.damm_pool.to_account_info(),
                ctx.accounts.position.to_account_info(),
                ctx.accounts.creator_base_account.to_account_info(),
                ctx.accounts.creator_quote_account.to_account_info(),
                ctx.accounts.token_a_vault.to_account_info(),
                ctx.accounts.token_b_vault.to_account_info(),
                ctx.accounts.base_mint.to_account_info(),
                ctx.accounts.quote_mint.to_account_info(),
                nft.to_account_info(),
                ctx.accounts.creator_authority.to_account_info(),
                ctx.accounts.token_base_program.to_account_info(),
                ctx.accounts.token_quote_program.to_account_info(),
                ctx.accounts.damm_event_authority.to_account_info(),
                ctx.accounts.damm_program.to_account_info(),
            ],
            &[creator_seeds],
        )?;

        let claimed = settle_wsol_harvest(
            &mut ctx.accounts.creator_quote_account,
            before,
            held_before,
            &ctx.accounts.creator_authority,
            &ctx.accounts.vault,
            &ctx.accounts.cranker,
            &ctx.accounts.token_quote_program,
            &ctx.accounts.system_program,
            creator_seeds,
        )?;
        let pool = &mut ctx.accounts.dev_pool;
        credit_fee(pool, claimed)?;
        emit!(DammV2FeesHarvested {
            mint,
            position: ctx.accounts.position.key(),
            amount: claimed,
        });
        Ok(())
    }

    /// Permissionless crank: claims whatever pump.fun creator fee has
    /// accrued to this program's `dbc-creator` PDA's own pump.fun
    /// `creator_vault` and splits it exactly like `deposit_fee`. Unlike
    /// `harvest_dbc_fees`/`harvest_damm_v2_fees` the fee lands as plain
    /// SOL directly on the PDA (pump.fun's `creator_vault` has no quote
    /// token account to unwrap), so this is a value check plus one
    /// system transfer, not a WSOL close. Note: nothing yet registers
    /// this PDA as any real mint's pump.fun `creator` (`devpool_client::
    /// pump_create` sets a `pad=pump_fun` launch's `creator` to the dev's
    /// own wallet — no `attach_pump_pool` equivalent exists), so this
    /// crank is real and ready but currently always returns
    /// `NothingToHarvest` until that registration exists.
    pub fn harvest_pump_fees(ctx: Context<HarvestPumpFees>) -> Result<()> {
        require!(
            ctx.accounts.pump_creator_vault.key()
                == pump_fun::creator_vault(&ctx.accounts.creator_authority.key()),
            DevPoolError::PumpAccountMismatch
        );
        require!(
            ctx.accounts.pump_event_authority.key() == pump_fun::event_authority(),
            DevPoolError::PumpAccountMismatch
        );
        require!(
            ctx.accounts.pump_program.key() == pump_fun::PUMP_FUN_PROGRAM_ID,
            DevPoolError::PumpAccountMismatch
        );

        let mint = ctx.accounts.dev_pool.mint;
        let creator_bump = ctx.bumps.creator_authority;
        let creator_seeds: &[&[u8]] = &[dbc::CREATOR_SEED, mint.as_ref(), &[creator_bump]];
        let before = ctx.accounts.creator_authority.lamports();

        let ix = pump_fun::collect_creator_fee_ix(&pump_fun::CollectCreatorFeeAccounts {
            creator: ctx.accounts.creator_authority.key(),
            creator_vault: ctx.accounts.pump_creator_vault.key(),
            event_authority: ctx.accounts.pump_event_authority.key(),
        });
        // No `invoke_signed`: the live IDL marks no account a signer —
        // the fee always lands on whichever pubkey the bonding curve's
        // own `creator` field names, permissionless by design (see this
        // module's own doc comment).
        anchor_lang::solana_program::program::invoke(
            &ix,
            &[
                ctx.accounts.creator_authority.to_account_info(),
                ctx.accounts.pump_creator_vault.to_account_info(),
                ctx.accounts.system_program.to_account_info(),
                ctx.accounts.pump_event_authority.to_account_info(),
                ctx.accounts.pump_program.to_account_info(),
            ],
        )?;

        let claimed = ctx
            .accounts
            .creator_authority
            .lamports()
            .saturating_sub(before);
        require!(claimed > 0, DevPoolError::NothingToHarvest);

        anchor_lang::system_program::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.creator_authority.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                },
                &[creator_seeds],
            ),
            claimed,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        credit_fee(pool, claimed)?;
        emit!(PumpFeesHarvested { mint, amount: claimed });
        Ok(())
    }

    /// The verifier posts a holder snapshot root for a forfeited pool.
    /// Roots are cumulative: each one may only raise the allocated total,
    /// and never above what the pool has credited to holders.
    pub fn post_holder_root(
        ctx: Context<PostHolderRoot>,
        root: [u8; 32],
        cumulative_total: u64,
    ) -> Result<()> {
        let pool = &mut ctx.accounts.dev_pool;
        // Forfeited, or credited by an expired milestone plan.
        require!(
            pool.forfeited || pool.holder_pool_total > 0,
            DevPoolError::NotForfeited
        );
        require!(root != [0; 32], DevPoolError::InvalidProof);
        require!(
            cumulative_total <= pool.holder_pool_total,
            DevPoolError::RootTotalTooHigh
        );
        require!(
            cumulative_total >= pool.holder_root_total,
            DevPoolError::RootNotMonotonic
        );
        // A new post replaces any pending root and restarts the window.
        let now = Clock::get()?.unix_timestamp;
        pool.pending_root = root;
        pool.pending_root_total = cumulative_total;
        pool.pending_root_at = now;
        emit!(HolderRootPosted {
            mint: pool.mint,
            root,
            cumulative_total,
            seq: pool.holder_root_seq.saturating_add(1),
            activates_at: now.saturating_add(math::HOLDER_ROOT_DELAY_SECS),
        });
        Ok(())
    }

    /// Permissionless: once the dispute window has passed, the pending
    /// root becomes the one holders claim against.
    pub fn activate_holder_root(ctx: Context<ActivateHolderRoot>) -> Result<()> {
        let pool = &mut ctx.accounts.dev_pool;
        require!(pool.pending_root != [0; 32], DevPoolError::NoPendingRoot);
        require!(
            pool.pending_root_due(Clock::get()?.unix_timestamp),
            DevPoolError::DisputeWindowOpen
        );
        pool.activate_pending_root();
        emit!(HolderRootActivated {
            mint: pool.mint,
            root: pool.holder_root,
            cumulative_total: pool.holder_root_total,
            seq: pool.holder_root_seq,
        });
        Ok(())
    }

    /// The admin drops a pending root inside its dispute window (a wrong
    /// split). The verifier then posts a corrected one.
    pub fn veto_holder_root(ctx: Context<VetoHolderRoot>) -> Result<()> {
        let pool = &mut ctx.accounts.dev_pool;
        require!(pool.pending_root != [0; 32], DevPoolError::NoPendingRoot);
        let root = pool.pending_root;
        pool.clear_pending_root();
        emit!(HolderRootVetoed {
            mint: pool.mint,
            root,
        });
        Ok(())
    }

    /// A holder claims their snapshot entitlement with a merkle proof.
    /// `cumulative_amount` is the wallet's total under the current root;
    /// the receipt makes the payout only what is new since the last claim.
    pub fn claim_holder_share(
        ctx: Context<ClaimHolderShare>,
        cumulative_amount: u64,
        proof: Vec<[u8; 32]>,
    ) -> Result<()> {
        let accounts = ctx.accounts;
        pay_holder_share(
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

    /// Keeper auto-pay: sends a holder their snapshot share without the
    /// holder signing. The payer covers the receipt rent and gets nothing.
    pub fn push_holder_share(
        ctx: Context<PushHolderShare>,
        cumulative_amount: u64,
        proof: Vec<[u8; 32]>,
    ) -> Result<()> {
        guards::push_holder_share_handler(ctx, cumulative_amount, proof)
    }

    /// The dev opts part of the fee share into shipped milestones.
    pub fn set_milestones(
        ctx: Context<SetMilestones>,
        count: u8,
        gated_bps: u16,
        deadline: i64,
        plan_hash: [u8; 32],
    ) -> Result<()> {
        guards::set_milestones_handler(ctx, count, gated_bps, deadline, plan_hash)
    }

    /// The verifier attests one shipped milestone.
    pub fn attest_milestone(
        ctx: Context<AttestMilestone>,
        index: u8,
        evidence_hash: [u8; 32],
    ) -> Result<()> {
        guards::attest_milestone_handler(ctx, index, evidence_hash)
    }

    /// Permissionless after the deadline: unattested share to holders.
    pub fn expire_milestones(ctx: Context<ExpireMilestones>) -> Result<()> {
        guards::expire_milestones_handler(ctx)
    }

    /// Anyone reports a dump the escrow cannot see.
    pub fn report_dump(ctx: Context<ReportDump>, evidence_hash: [u8; 32]) -> Result<()> {
        guards::report_dump_handler(ctx, evidence_hash)
    }

    /// The verifier confirms a report; the admin then has 24h to veto.
    pub fn confirm_dump(ctx: Context<ConfirmDump>, bounty_bps: u16) -> Result<()> {
        guards::confirm_dump_handler(ctx, bounty_bps)
    }

    pub fn reject_dump(ctx: Context<RejectDump>) -> Result<()> {
        guards::reject_dump_handler(ctx)
    }

    /// Permissionless after the veto window: forfeit, burn, bounty, revoke.
    pub fn execute_dump(ctx: Context<ExecuteDump>) -> Result<()> {
        guards::execute_dump_handler(ctx)
    }

    /// Permissionless: sends the ecosystem share accrued so far to the
    /// treasury recorded in this pool at launch, and nowhere else.
    pub fn sweep_ecosystem(ctx: Context<SweepEcosystem>) -> Result<()> {
        let pool = &ctx.accounts.dev_pool;
        let owed = pool.ecosystem_owed();
        require!(owed > 0, DevPoolError::NothingToSweep);
        let payout = owed.min(spendable(&ctx.accounts.vault, pool));
        require!(payout > 0, DevPoolError::VaultEmpty);
        pay_from_vault(
            &ctx.accounts.vault,
            &ctx.accounts.ecosystem_treasury.to_account_info(),
            &ctx.accounts.system_program,
            pool,
            payout,
        )?;

        let pool = &mut ctx.accounts.dev_pool;
        pool.ecosystem_swept = pool.ecosystem_swept.saturating_add(payout);
        emit!(EcosystemSwept {
            mint: pool.mint,
            treasury: pool.ecosystem_treasury,
            amount: payout,
        });
        Ok(())
    }
}

/// Shared tail of both harvest paths: measures the WSOL the claim added,
/// closes the temporary WSOL account into the creator PDA, sends the fee
/// to the vault and the account rent back to the cranker who funded it.
#[allow(clippy::too_many_arguments)]
fn settle_wsol_harvest<'info>(
    quote_account: &mut Box<InterfaceAccount<'info, TokenAccount>>,
    before: u64,
    held_before: u64,
    creator_authority: &SystemAccount<'info>,
    vault: &SystemAccount<'info>,
    cranker: &Signer<'info>,
    token_program: &Interface<'info, TokenInterface>,
    system_program: &Program<'info, System>,
    creator_seeds: &[&[u8]],
) -> Result<u64> {
    quote_account.reload()?;
    let claimed = quote_account.amount.saturating_sub(before);
    require!(claimed > 0, DevPoolError::NothingToHarvest);

    anchor_spl::token_interface::close_account(CpiContext::new_with_signer(
        token_program.to_account_info(),
        anchor_spl::token_interface::CloseAccount {
            account: quote_account.to_account_info(),
            destination: creator_authority.to_account_info(),
            authority: creator_authority.to_account_info(),
        },
        &[creator_seeds],
    ))?;
    // Refund only the WSOL account rent this transaction added; lamports
    // already on the PDA before the harvest stay where they are.
    let refund = creator_authority
        .lamports()
        .saturating_sub(held_before)
        .saturating_sub(claimed);
    for (to, amount) in [
        (vault.to_account_info(), claimed),
        (cranker.to_account_info(), refund),
    ] {
        if amount == 0 {
            continue;
        }
        anchor_lang::system_program::transfer(
            CpiContext::new_with_signer(
                system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: creator_authority.to_account_info(),
                    to,
                },
                &[creator_seeds],
            ),
            amount,
        )?;
    }
    Ok(claimed)
}

/// Splits one incoming fee: ecosystem share first, the rest to the dev's
/// vesting bucket, or to holders once the pool is forfeited.
fn credit_fee(pool: &mut DevPool, amount: u64) -> Result<()> {
    let (eco, rest) = split_fee(amount, pool.ecosystem_bps);
    pool.ecosystem_accrued = pool
        .ecosystem_accrued
        .checked_add(eco)
        .ok_or(DevPoolError::MathOverflow)?;
    if pool.forfeited {
        credit_holders(pool, rest)?;
    } else {
        pool.total_deposited = pool
            .total_deposited
            .checked_add(rest)
            .ok_or(DevPoolError::MathOverflow)?;
    }
    emit!(FeeDeposited {
        mint: pool.mint,
        amount,
        to_ecosystem: eco,
        to_holder_pool: pool.forfeited,
    });
    Ok(())
}

fn credit_holders(pool: &mut DevPool, amount: u64) -> Result<()> {
    pool.holder_pool_lamports = pool
        .holder_pool_lamports
        .checked_add(amount)
        .ok_or(DevPoolError::MathOverflow)?;
    pool.holder_pool_total = pool
        .holder_pool_total
        .checked_add(amount)
        .ok_or(DevPoolError::MathOverflow)?;
    Ok(())
}

/// One holder payout against the active (or now-due pending) root. The
/// money goes only to `holder`, the wallet in the merkle leaf; the receipt
/// makes repeat calls pay only what is new.
#[allow(clippy::too_many_arguments)]
fn pay_holder_share<'info>(
    pool: &mut Account<'info, DevPool>,
    vault: &SystemAccount<'info>,
    holder: &AccountInfo<'info>,
    receipt: &mut Account<'info, HolderReceipt>,
    receipt_bump: u8,
    system_program: &Program<'info, System>,
    cumulative_amount: u64,
    proof: &[[u8; 32]],
) -> Result<()> {
    if pool.pending_root_due(Clock::get()?.unix_timestamp) {
        pool.activate_pending_root();
    }
    require!(pool.holder_root != [0; 32], DevPoolError::NoHolderRoot);
    require!(
        proof.len() <= merkle::MAX_PROOF_LEN,
        DevPoolError::ProofTooLong
    );
    let pool_key = pool.key();
    let holder_key = holder.key();
    let leaf = merkle::leaf_hash(&pool_key, &holder_key, cumulative_amount);
    require!(
        merkle::verify(&pool.holder_root, leaf, proof),
        DevPoolError::InvalidProof
    );

    let owed = cumulative_amount.saturating_sub(receipt.claimed);
    require!(owed > 0, DevPoolError::ShareTooSmall);
    let payout = owed
        .min(pool.holder_pool_lamports)
        .min(spendable(vault, pool));
    require!(payout > 0, DevPoolError::VaultEmpty);
    pay_from_vault(vault, holder, system_program, pool, payout)?;

    pool.holder_pool_lamports = pool.holder_pool_lamports.saturating_sub(payout);
    receipt.pool = pool_key;
    receipt.holder = holder_key;
    receipt.claimed = receipt.claimed.saturating_add(payout);
    receipt.bump = receipt_bump;

    emit!(HolderClaimed {
        mint: pool.mint,
        holder: holder_key,
        amount: payout,
    });
    Ok(())
}

/// Pays `amount` committed tokens out of the escrow; the pool PDA is the
/// escrow's token authority.
fn release_from_escrow<'info>(
    escrow: &InterfaceAccount<'info, TokenAccount>,
    destination: &InterfaceAccount<'info, TokenAccount>,
    mint: &InterfaceAccount<'info, Mint>,
    pool: &Account<'info, DevPool>,
    token_program: &Program<'info, Token>,
    amount: u64,
) -> Result<()> {
    let seeds: &[&[u8]] = &[b"dev-pool", pool.mint.as_ref(), &[pool.bump]];
    anchor_spl::token_interface::transfer_checked(
        CpiContext::new_with_signer(
            token_program.to_account_info(),
            TransferChecked {
                from: escrow.to_account_info(),
                mint: mint.to_account_info(),
                to: destination.to_account_info(),
                authority: pool.to_account_info(),
            },
            &[seeds],
        ),
        amount,
        mint.decimals,
    )
}

/// Vault lamports above the rent reserve.
fn spendable(vault: &SystemAccount<'_>, pool: &DevPool) -> u64 {
    vault.lamports().saturating_sub(pool.vault_reserve)
}

fn pay_from_vault<'info>(
    vault: &SystemAccount<'info>,
    to: &AccountInfo<'info>,
    system_program: &Program<'info, System>,
    pool: &DevPool,
    amount: u64,
) -> Result<()> {
    let seeds: &[&[u8]] = &[b"dev-pool-vault", pool.mint.as_ref(), &[pool.vault_bump]];
    anchor_lang::system_program::transfer(
        CpiContext::new_with_signer(
            system_program.to_account_info(),
            anchor_lang::system_program::Transfer {
                from: vault.to_account_info(),
                to: to.clone(),
            },
            &[seeds],
        ),
        amount,
    )
}

#[derive(Accounts)]
#[instruction(verifier: Pubkey, ecosystem_treasury: Pubkey)]
pub struct InitConfig<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,

    #[account(init, payer = admin, space = Config::SPACE, seeds = [b"config"], bump)]
    pub config: Account<'info, Config>,

    #[account(constraint = program.programdata_address()? == Some(program_data.key()) @ DevPoolError::NotUpgradeAuthority)]
    pub program: Program<'info, crate::program::DevPool>,

    #[account(constraint = program_data.upgrade_authority_address == Some(admin.key()) @ DevPoolError::NotUpgradeAuthority)]
    pub program_data: Account<'info, ProgramData>,

    /// Registers the program-wide default treasury in the same breath, so
    /// it is immediately usable by `initialize_pool` (see
    /// `TreasuryRegistration`).
    #[account(
        init_if_needed,
        payer = admin,
        space = TreasuryRegistration::SPACE,
        seeds = [b"treasury", ecosystem_treasury.as_ref()],
        bump,
    )]
    pub treasury_registration: Account<'info, TreasuryRegistration>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(new_admin: Pubkey, verifier: Pubkey, ecosystem_treasury: Pubkey)]
pub struct UpdateConfig<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,

    #[account(mut, seeds = [b"config"], bump = config.bump, has_one = admin @ DevPoolError::NotAdmin)]
    pub config: Account<'info, Config>,

    /// Re-registers the (possibly new) default treasury; see `InitConfig`.
    #[account(
        init_if_needed,
        payer = admin,
        space = TreasuryRegistration::SPACE,
        seeds = [b"treasury", ecosystem_treasury.as_ref()],
        bump,
    )]
    pub treasury_registration: Account<'info, TreasuryRegistration>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(treasury: Pubkey)]
pub struct RegisterTreasury<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = admin @ DevPoolError::NotAdmin)]
    pub config: Account<'info, Config>,

    #[account(
        init_if_needed,
        payer = admin,
        space = TreasuryRegistration::SPACE,
        seeds = [b"treasury", treasury.as_ref()],
        bump,
    )]
    pub treasury_registration: Account<'info, TreasuryRegistration>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct VerifyDev<'info> {
    #[account(mut)]
    pub verifier: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = verifier @ DevPoolError::NotVerifier)]
    pub config: Account<'info, Config>,

    /// CHECK: only its key is recorded; the dev does not sign.
    pub dev: UncheckedAccount<'info>,

    #[account(
        init_if_needed,
        payer = verifier,
        space = VerifiedDev::SPACE,
        seeds = [b"verified", dev.key().as_ref()],
        bump,
    )]
    pub verified_dev: Account<'info, VerifiedDev>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct RevokeDev<'info> {
    pub verifier: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = verifier @ DevPoolError::NotVerifier)]
    pub config: Account<'info, Config>,

    #[account(mut, seeds = [b"verified", verified_dev.dev.as_ref()], bump = verified_dev.bump)]
    pub verified_dev: Account<'info, VerifiedDev>,
}

#[derive(Accounts)]
pub struct InitializePool<'info> {
    #[account(mut)]
    pub dev: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump)]
    pub config: Account<'info, Config>,

    #[account(
        seeds = [b"verified", dev.key().as_ref()],
        bump = verified_dev.bump,
        constraint = verified_dev.dev == dev.key() @ DevPoolError::NotVerified,
    )]
    pub verified_dev: Account<'info, VerifiedDev>,

    pub mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        mut,
        constraint = dev_token_account.mint == mint.key() @ DevPoolError::MintMismatch,
        constraint = dev_token_account.owner == dev.key() @ DevPoolError::NotDevOwned,
    )]
    pub dev_token_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        init,
        payer = dev,
        space = DevPool::SPACE,
        seeds = [b"dev-pool", mint.key().as_ref()],
        bump,
    )]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", mint.key().as_ref()], bump)]
    pub vault: SystemAccount<'info>,

    /// Holds the committed tokens; only this program (as `dev_pool`) can
    /// move them, through `release_tokens` and `exit_lock`.
    #[account(
        init,
        payer = dev,
        seeds = [b"escrow", mint.key().as_ref()],
        bump,
        token::mint = mint,
        token::authority = dev_pool,
        token::token_program = token_program,
    )]
    pub escrow: Box<InterfaceAccount<'info, TokenAccount>>,

    /// Where this pool's ecosystem share will be swept: the program
    /// default, or (chapter-backed launch) the dev's chapter's
    /// `pool_wallet`. Must be an active `TreasuryRegistration`.
    /// CHECK: not read, only recorded; `treasury_registration` proves it
    /// is admin-approved.
    pub ecosystem_treasury: UncheckedAccount<'info>,

    #[account(
        seeds = [b"treasury", ecosystem_treasury.key().as_ref()],
        bump = treasury_registration.bump,
        constraint = treasury_registration.treasury == ecosystem_treasury.key()
            && treasury_registration.active @ DevPoolError::TreasuryNotRegistered,
    )]
    pub treasury_registration: Account<'info, TreasuryRegistration>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct DepositFee<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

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

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    /// CHECK: the plan PDA; may be empty when the dev never set one.
    #[account(seeds = [b"milestones", dev_pool.key().as_ref()], bump)]
    pub milestone_plan: UncheckedAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ReleaseTokens<'info> {
    #[account(address = dev_pool.dev @ DevPoolError::NotTheDev)]
    pub dev: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, address = dev_pool.escrow @ DevPoolError::WrongEscrow)]
    pub escrow: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut, constraint = destination.mint == dev_pool.mint @ DevPoolError::MintMismatch)]
    pub destination: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub mint: Box<InterfaceAccount<'info, Mint>>,

    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct ExitLock<'info> {
    #[account(address = dev_pool.dev @ DevPoolError::NotTheDev)]
    pub dev: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, address = dev_pool.escrow @ DevPoolError::WrongEscrow)]
    pub escrow: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut, constraint = destination.mint == dev_pool.mint @ DevPoolError::MintMismatch)]
    pub destination: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut, seeds = [b"verified", dev_pool.dev.as_ref()], bump = verified_dev.bump)]
    pub verified_dev: Account<'info, VerifiedDev>,

    /// CHECK: the plan PDA; may be empty when the dev never set one.
    #[account(seeds = [b"milestones", dev_pool.key().as_ref()], bump)]
    pub milestone_plan: UncheckedAccount<'info>,

    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct ClaimHolderShare<'info> {
    #[account(mut, constraint = holder.key() != dev_pool.dev @ DevPoolError::DevCannotClaimHolderShare)]
    pub holder: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    #[account(
        init_if_needed,
        payer = holder,
        space = HolderReceipt::SPACE,
        seeds = [b"holder-receipt", dev_pool.key().as_ref(), holder.key().as_ref()],
        bump,
    )]
    pub receipt: Account<'info, HolderReceipt>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AttachDbcPool<'info> {
    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    /// CHECK: owner, size and discriminator checked in `dbc::read_pool`.
    pub dbc_pool: UncheckedAccount<'info>,

    /// CHECK: PDA only; holds the DBC creator role for this mint.
    #[account(seeds = [dbc::CREATOR_SEED, dev_pool.mint.as_ref()], bump)]
    pub creator_authority: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct HarvestDbcFees<'info> {
    #[account(mut)]
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    /// CHECK: PDA; signs the DBC claim and briefly holds the unwrapped SOL.
    #[account(mut, seeds = [dbc::CREATOR_SEED, dev_pool.mint.as_ref()], bump)]
    pub creator_authority: SystemAccount<'info>,

    /// Base-token account of the creator PDA (DBC requires one; base fees
    /// are not claimed).
    #[account(
        mut,
        constraint = creator_base_account.owner == creator_authority.key() @ DevPoolError::DbcAccountMismatch,
        constraint = creator_base_account.mint == dev_pool.mint @ DevPoolError::MintMismatch,
    )]
    pub creator_base_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// Temporary WSOL account of the creator PDA, created by the cranker
    /// in the same transaction and closed here.
    #[account(
        mut,
        constraint = creator_quote_account.owner == creator_authority.key() @ DevPoolError::DbcAccountMismatch,
        constraint = creator_quote_account.mint == dbc::NATIVE_MINT @ DevPoolError::QuoteNotSol,
    )]
    pub creator_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: must be the pool recorded by `attach_dbc_pool`.
    #[account(mut, address = dev_pool.dbc_pool @ DevPoolError::DbcAccountMismatch)]
    pub dbc_pool: UncheckedAccount<'info>,

    /// CHECK: checked against the derived DBC pool authority.
    pub dbc_pool_authority: UncheckedAccount<'info>,

    /// CHECK: checked against the pool's recorded base vault.
    #[account(mut)]
    pub base_vault: UncheckedAccount<'info>,

    /// CHECK: checked against the pool's recorded quote vault.
    #[account(mut)]
    pub quote_vault: UncheckedAccount<'info>,

    #[account(address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(address = dbc::NATIVE_MINT @ DevPoolError::QuoteNotSol)]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    pub token_base_program: Interface<'info, TokenInterface>,
    pub token_quote_program: Interface<'info, TokenInterface>,

    /// CHECK: checked against the derived DBC event authority.
    pub dbc_event_authority: UncheckedAccount<'info>,

    /// CHECK: the deployed Meteora DBC program.
    #[account(address = dbc::DBC_PROGRAM_ID)]
    pub dbc_program: UncheckedAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct HarvestDammV2Fees<'info> {
    #[account(mut)]
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    /// CHECK: PDA; holds the position NFT and signs the claim.
    #[account(mut, seeds = [dbc::CREATOR_SEED, dev_pool.mint.as_ref()], bump)]
    pub creator_authority: SystemAccount<'info>,

    /// Receives base-token fees; they stay with the PDA.
    #[account(
        mut,
        constraint = creator_base_account.owner == creator_authority.key() @ DevPoolError::DammAccountMismatch,
        constraint = creator_base_account.mint == dev_pool.mint @ DevPoolError::MintMismatch,
    )]
    pub creator_base_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        constraint = creator_quote_account.owner == creator_authority.key() @ DevPoolError::DammAccountMismatch,
        constraint = creator_quote_account.mint == dbc::NATIVE_MINT @ DevPoolError::QuoteNotSol,
    )]
    pub creator_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: owner + discriminator checked in `damm_v2::read_pool`.
    pub damm_pool: UncheckedAccount<'info>,

    /// CHECK: owner + discriminator checked in `damm_v2::read_position`.
    #[account(mut)]
    pub position: UncheckedAccount<'info>,

    pub position_nft_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: the fixed DAMM v2 pool authority.
    #[account(address = damm_v2::POOL_AUTHORITY)]
    pub damm_pool_authority: UncheckedAccount<'info>,

    /// CHECK: checked against the pool's token A vault.
    #[account(mut)]
    pub token_a_vault: UncheckedAccount<'info>,

    /// CHECK: checked against the pool's token B vault.
    #[account(mut)]
    pub token_b_vault: UncheckedAccount<'info>,

    #[account(address = dev_pool.mint @ DevPoolError::MintMismatch)]
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(address = dbc::NATIVE_MINT @ DevPoolError::QuoteNotSol)]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    pub token_base_program: Interface<'info, TokenInterface>,
    pub token_quote_program: Interface<'info, TokenInterface>,

    /// CHECK: checked against the derived DAMM v2 event authority.
    pub damm_event_authority: UncheckedAccount<'info>,

    /// CHECK: the deployed Meteora DAMM v2 program.
    #[account(address = damm_v2::DAMM_V2_PROGRAM_ID)]
    pub damm_program: UncheckedAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct HarvestPumpFees<'info> {
    #[account(mut)]
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    /// CHECK: PDA; the `creator` this harvest claims a pump.fun fee for
    /// (no mint currently has this PDA registered as its pump.fun
    /// `creator` — see `harvest_pump_fees`'s own doc comment), briefly
    /// holds the claimed SOL.
    #[account(mut, seeds = [dbc::CREATOR_SEED, dev_pool.mint.as_ref()], bump)]
    pub creator_authority: SystemAccount<'info>,

    /// CHECK: checked against the derived pump.fun `creator-vault` PDA.
    #[account(mut)]
    pub pump_creator_vault: UncheckedAccount<'info>,

    /// CHECK: checked against pump.fun's fixed event-CPI authority.
    pub pump_event_authority: UncheckedAccount<'info>,

    /// CHECK: checked against pump.fun's own deployed program id.
    pub pump_program: UncheckedAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct PostHolderRoot<'info> {
    pub verifier: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = verifier @ DevPoolError::NotVerifier)]
    pub config: Account<'info, Config>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,
}

#[derive(Accounts)]
pub struct ActivateHolderRoot<'info> {
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,
}

#[derive(Accounts)]
pub struct VetoHolderRoot<'info> {
    pub admin: Signer<'info>,

    #[account(seeds = [b"config"], bump = config.bump, has_one = admin @ DevPoolError::NotAdmin)]
    pub config: Account<'info, Config>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,
}

#[derive(Accounts)]
pub struct SweepEcosystem<'info> {
    pub cranker: Signer<'info>,

    #[account(mut, seeds = [b"dev-pool", dev_pool.mint.as_ref()], bump = dev_pool.bump)]
    pub dev_pool: Account<'info, DevPool>,

    #[account(mut, seeds = [b"dev-pool-vault", dev_pool.mint.as_ref()], bump = dev_pool.vault_bump)]
    pub vault: SystemAccount<'info>,

    /// CHECK: must be the treasury recorded in this pool at launch.
    #[account(mut, address = dev_pool.ecosystem_treasury @ DevPoolError::WrongTreasury)]
    pub ecosystem_treasury: UncheckedAccount<'info>,

    pub system_program: Program<'info, System>,
}

#[event]
pub struct ConfigUpdated {
    pub admin: Pubkey,
    pub verifier: Pubkey,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
    pub min_verified_score: u16,
}

#[event]
pub struct TreasuryRegistered {
    pub treasury: Pubkey,
    pub active: bool,
    pub by: Pubkey,
}

#[event]
pub struct DevVerified {
    pub dev: Pubkey,
    pub score: u16,
    pub expires_at: i64,
    pub evidence_hash: [u8; 32],
}

#[event]
pub struct DevRevoked {
    pub dev: Pubkey,
    pub by_dump: bool,
}

#[event]
pub struct PoolInitialized {
    pub mint: Pubkey,
    pub dev: Pubkey,
    pub committed_lock_amount: u64,
    pub vesting_duration_secs: i64,
    pub allowed_sell_bps: u16,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
}

#[event]
pub struct FeeDeposited {
    pub mint: Pubkey,
    pub amount: u64,
    pub to_ecosystem: u64,
    pub to_holder_pool: bool,
}

#[event]
pub struct DevClaimed {
    pub mint: Pubkey,
    pub amount: u64,
}

#[event]
pub struct TokensReleased {
    pub mint: Pubkey,
    pub amount: u64,
    pub released_total: u64,
}

#[event]
pub struct PoolForfeited {
    pub mint: Pubkey,
    pub tokens_released: u64,
    pub forfeited_unvested: u64,
    /// Exited before vesting ended (the dev's verification was revoked).
    pub early: bool,
}

#[event]
pub struct HolderClaimed {
    pub mint: Pubkey,
    pub holder: Pubkey,
    pub amount: u64,
}

#[event]
pub struct DbcPoolAttached {
    pub mint: Pubkey,
    pub dbc_pool: Pubkey,
}

#[event]
pub struct DbcFeesHarvested {
    pub mint: Pubkey,
    pub amount: u64,
}

#[event]
pub struct DammV2FeesHarvested {
    pub mint: Pubkey,
    pub position: Pubkey,
    pub amount: u64,
}

#[event]
pub struct PumpFeesHarvested {
    pub mint: Pubkey,
    pub amount: u64,
}

#[event]
pub struct HolderRootPosted {
    pub mint: Pubkey,
    pub root: [u8; 32],
    pub cumulative_total: u64,
    pub seq: u32,
    pub activates_at: i64,
}

#[event]
pub struct HolderRootActivated {
    pub mint: Pubkey,
    pub root: [u8; 32],
    pub cumulative_total: u64,
    pub seq: u32,
}

#[event]
pub struct HolderRootVetoed {
    pub mint: Pubkey,
    pub root: [u8; 32],
}

#[event]
pub struct EcosystemSwept {
    pub mint: Pubkey,
    pub treasury: Pubkey,
    pub amount: u64,
}

#[error_code]
pub enum DevPoolError {
    #[msg("vesting must be at least 30 days")]
    InvalidVestingDuration,
    #[msg("allowed sell must be at most 2000 bps (20%)")]
    InvalidBps,
    #[msg("dev must hold a nonzero balance to commit at initialize")]
    NoCommittedBalance,
    #[msg("deposit amount must be > 0")]
    ZeroAmount,
    #[msg("token account mint does not match the pool's mint")]
    MintMismatch,
    #[msg("token account is not owned by the dev")]
    NotDevOwned,
    #[msg("only the pool's dev can claim")]
    NotTheDev,
    #[msg("nothing has vested yet")]
    NothingVestedYet,
    #[msg("vault has nothing spendable")]
    VaultEmpty,
    #[msg("pool is already forfeited")]
    AlreadyForfeited,
    #[msg("holder pool is empty")]
    HolderPoolEmpty,
    #[msg("signer holds none of this mint")]
    NotAHolder,
    #[msg("token account is not owned by the holder")]
    NotHolderOwned,
    #[msg("mint supply is zero")]
    ZeroSupply,
    #[msg("nothing owed to this wallet")]
    ShareTooSmall,
    #[msg("math overflow")]
    MathOverflow,
    #[msg("signer is not the program's upgrade authority")]
    NotUpgradeAuthority,
    #[msg("signer is not the config admin")]
    NotAdmin,
    #[msg("signer is not the config verifier")]
    NotVerifier,
    #[msg("ecosystem share is above the 20% cap")]
    EcosystemBpsTooHigh,
    #[msg("dev is not verified")]
    NotVerified,
    #[msg("dev verification is revoked")]
    DevRevoked,
    #[msg("dev verification has expired")]
    VerificationExpired,
    #[msg("dev verification score is below the minimum")]
    ScoreTooLow,
    #[msg("mint authority must be revoked (fixed supply) before a pool opens")]
    MintAuthorityActive,
    #[msg("freeze authority must be revoked before a pool opens")]
    FreezeAuthorityActive,
    #[msg("the pool's dev cannot claim the holder share")]
    DevCannotClaimHolderShare,
    #[msg("nothing accrued for the ecosystem treasury")]
    NothingToSweep,
    #[msg("account is not this pool's ecosystem treasury")]
    WrongTreasury,
    #[msg("ecosystem_treasury is not an active registration (register_treasury, or init_config/update_config for the default)")]
    TreasuryNotRegistered,
    #[msg("token account is not this pool's escrow")]
    WrongEscrow,
    #[msg("pool is not forfeited")]
    NotForfeited,
    #[msg("no holder snapshot root posted yet")]
    NoHolderRoot,
    #[msg("merkle proof does not match the holder root")]
    InvalidProof,
    #[msg("merkle proof is too long")]
    ProofTooLong,
    #[msg("root total is above what the pool credited to holders")]
    RootTotalTooHigh,
    #[msg("a new root cannot lower the allocated total")]
    RootNotMonotonic,
    #[msg("account is not a Meteora DBC virtual pool")]
    NotADbcPool,
    #[msg("a DBC pool is already attached")]
    DbcPoolAlreadyAttached,
    #[msg("the DBC pool's creator role is not held by this program")]
    DbcCreatorNotHeld,
    #[msg("DBC account does not match the attached pool")]
    DbcAccountMismatch,
    #[msg("only SOL-quoted DBC pools are supported")]
    QuoteNotSol,
    #[msg("no creator fee to harvest")]
    NothingToHarvest,
    #[msg("account is not a Meteora DAMM v2 pool or position")]
    NotADammPool,
    #[msg("DAMM v2 account does not match the pool or position")]
    DammAccountMismatch,
    #[msg("the position NFT is not held by this program")]
    DammPositionNotHeld,
    #[msg("pump.fun account does not match the derived creator-vault or fixed program ids")]
    PumpAccountMismatch,
    #[msg("only legacy SPL Token mints are supported")]
    Token2022NotSupported,
    #[msg("release is above the remaining sell allowance")]
    SellAllowanceExceeded,
    #[msg("nothing left in the escrow to release")]
    NothingToRelease,
    #[msg("no holder root is pending")]
    NoPendingRoot,
    #[msg("the holder root's 24h dispute window has not passed")]
    DisputeWindowOpen,
    #[msg("milestone plan does not belong to this pool")]
    WrongMilestonePlan,
    #[msg("milestones: 1-8, gated share 1-10000 bps, deadline in the future")]
    InvalidMilestones,
    #[msg("the milestone deadline has passed")]
    MilestoneDeadlinePassed,
    #[msg("the milestone deadline has not passed yet")]
    MilestoneDeadlineNotReached,
    #[msg("milestone already attested")]
    MilestoneAlreadyAttested,
    #[msg("nothing new to forfeit")]
    NothingToForfeit,
    #[msg("bounty above the 10% cap")]
    BountyTooHigh,
    #[msg("dump report is not in the right state for this")]
    WrongReportStatus,
    #[msg("account is not the dump reporter")]
    WrongReporter,
}
