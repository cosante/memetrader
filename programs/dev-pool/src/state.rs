//! On-chain account layouts. Field order is the Borsh wire format: the
//! off-chain mirror in `crates/devpool_client` must match byte for byte.

use anchor_lang::prelude::*;

/// Program-wide settings. Written once by the program's upgrade authority
/// (`init_config`), then only by `admin`. Values are copied into each pool
/// at launch, so a later change never touches an existing pool's split or
/// treasury.
#[account]
pub struct Config {
    pub admin: Pubkey,
    /// Signs `verify_dev` / `revoke_dev` after the off-chain checks
    /// (`crates/verified`: Superteam Earn wins, GitHub proof, rug record).
    pub verifier: Pubkey,
    /// Wallet the ecosystem (Superteam) share is swept to.
    pub ecosystem_treasury: Pubkey,
    /// Ecosystem share of every fee, <= `math::MAX_ECOSYSTEM_BPS`.
    pub ecosystem_bps: u16,
    /// Minimum `VerifiedDev.score` allowed to open a pool.
    pub min_verified_score: u16,
    pub bump: u8,
}

impl Config {
    pub const SPACE: usize = 8 + 32 * 3 + 2 + 2 + 1;
}

/// An admin-approved destination for a pool's ecosystem share (PDA
/// `["treasury", treasury.as_ref()]`). `init_config`/`update_config`
/// auto-register their own `ecosystem_treasury` (the program-wide
/// default); `register_treasury` adds any other one — in practice a
/// Superteam chapter's `pool_wallet` (`parabolic_index::chapters`) — so a
/// dev's `initialize_pool` can only route the ecosystem share to a
/// treasury the operator actually approved, never an arbitrary wallet a
/// client happens to pass in.
#[account]
pub struct TreasuryRegistration {
    pub treasury: Pubkey,
    pub active: bool,
    pub bump: u8,
}

impl TreasuryRegistration {
    pub const SPACE: usize = 8 + 32 + 1 + 1;
}

/// One record per dev wallet: proof the verifier checked this builder.
#[account]
pub struct VerifiedDev {
    pub dev: Pubkey,
    pub score: u16,
    pub verified_at: i64,
    pub expires_at: i64,
    /// Set by `revoke_dev`, and automatically by `exit_lock` when one of
    /// this dev's pools is forfeited. Only a fresh `verify_dev` clears it.
    pub revoked: bool,
    /// sha256 of the off-chain evidence bundle the score came from.
    pub evidence_hash: [u8; 32],
    pub bump: u8,
}

impl VerifiedDev {
    pub const SPACE: usize = 8 + 32 + 2 + 8 + 8 + 1 + 32 + 1;
}

/// Per-launch pool. The first 13 fields are the v1 layout unchanged; v2
/// fields are appended.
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
    /// Dev bucket: lamports deposited for the dev (after the ecosystem cut).
    pub total_deposited: u64,
    pub claimed_lamports: u64,
    pub forfeited: bool,
    pub forfeited_at: i64,
    /// Holder bucket still in the vault.
    pub holder_pool_lamports: u64,
    // ---- v2 ----
    /// Every lamport ever credited to holders (basis for per-wallet claims).
    pub holder_pool_total: u64,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
    pub ecosystem_accrued: u64,
    pub ecosystem_swept: u64,
    /// Rent-exempt floor kept in the vault so payouts never fail on rent.
    pub vault_reserve: u64,
    /// Program-owned token account (PDA ["escrow", mint], authority = this
    /// pool) holding the committed tokens. Only `release_tokens` (up to
    /// the sell tolerance) and `exit_lock` (forfeits) move them out.
    pub escrow: Pubkey,
    /// Current cumulative holder-claim merkle root (zero until posted).
    pub holder_root: [u8; 32],
    /// Lamports the current root allocates in total; <= holder_pool_total.
    pub holder_root_total: u64,
    pub holder_root_seq: u32,
    /// Meteora DBC pool whose creator role this program holds, or default
    /// when the launch routes fees through `deposit_fee` instead.
    pub dbc_pool: Pubkey,
    /// Committed tokens paid out of the escrow so far.
    pub released_tokens: u64,
    /// Holder root waiting out the dispute window (zero when none).
    pub pending_root: [u8; 32],
    pub pending_root_total: u64,
    pub pending_root_at: i64,
}

impl DevPool {
    pub const SPACE: usize = 8
        + 32 + 32 + 1 + 1 + 8 + 8 + 8 + 2 + 8 + 8 + 1 + 8 + 8 // v1
        + 8 + 32 + 2 + 8 + 8 + 8 // v2
        + 32 + 32 + 8 + 4 // v2 anti-grief + holder snapshot
        + 32 // v2 Meteora DBC
        + 8 // v2 escrow: released_tokens
        + 32 + 8 + 8; // v2 holder-root dispute window

    /// The pending root, once its dispute window has passed.
    pub fn pending_root_due(&self, now: i64) -> bool {
        self.pending_root != [0; 32]
            && now >= self.pending_root_at.saturating_add(crate::math::HOLDER_ROOT_DELAY_SECS)
    }

    /// Makes the pending root the claimable one.
    pub fn activate_pending_root(&mut self) {
        self.holder_root = self.pending_root;
        self.holder_root_total = self.pending_root_total;
        self.holder_root_seq = self.holder_root_seq.saturating_add(1);
        self.clear_pending_root();
    }

    pub fn clear_pending_root(&mut self) {
        self.pending_root = [0; 32];
        self.pending_root_total = 0;
        self.pending_root_at = 0;
    }

    pub fn ecosystem_owed(&self) -> u64 {
        self.ecosystem_accrued.saturating_sub(self.ecosystem_swept)
    }
}

/// One per (pool, holder wallet): what that wallet already took.
#[account]
pub struct HolderReceipt {
    pub pool: Pubkey,
    pub holder: Pubkey,
    pub claimed: u64,
    pub bump: u8,
}

impl HolderReceipt {
    pub const SPACE: usize = 8 + 32 + 32 + 8 + 1;
}

/// Optional per-launch "proof of shipping" plan (PDA ["milestones", pool]).
/// The dev opts in once; `gated_bps` of the dev's fee share then unlocks
/// only as the verifier attests shipped milestones (a tagged release, a
/// live deploy), never by time. What is still unattested at `deadline`
/// goes to holders.
#[account]
pub struct MilestonePlan {
    pub pool: Pubkey,
    pub gated_bps: u16,
    pub count: u8,
    /// Bit i set: milestone i attested.
    pub attested_mask: u8,
    pub deadline: i64,
    /// sha256 of the published milestone list (what each one means).
    pub plan_hash: [u8; 32],
    /// Per-milestone evidence hash recorded by the verifier.
    pub evidence: [[u8; 32]; 8],
    /// Lamports of the gated share already credited to holders after the
    /// deadline.
    pub credited_to_holders: u64,
    pub bump: u8,
}

impl MilestonePlan {
    pub const SPACE: usize = 8 + 32 + 2 + 1 + 1 + 8 + 32 + 32 * 8 + 8 + 1;

    pub fn attested(&self) -> u8 {
        self.attested_mask.count_ones() as u8
    }

    pub fn expired(&self, now: i64) -> bool {
        now > self.deadline
    }
}

/// One open dump report per pool (PDA ["dump-report", pool]).
#[account]
pub struct DumpReport {
    pub pool: Pubkey,
    pub reporter: Pubkey,
    /// sha256 of the evidence bundle (sibling-wallet transfers, sells).
    pub evidence_hash: [u8; 32],
    pub filed_at: i64,
    pub status: u8,
    pub confirmed_at: i64,
    pub bounty_bps: u16,
    pub bump: u8,
}

impl DumpReport {
    pub const SPACE: usize = 8 + 32 + 32 + 32 + 8 + 1 + 8 + 2 + 1;
    pub const FILED: u8 = 0;
    pub const CONFIRMED: u8 = 1;
    pub const EXECUTED: u8 = 2;
}
