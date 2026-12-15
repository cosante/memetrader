//! Decoders for the program's accounts. Field order mirrors
//! `programs/dev-pool/src/state.rs` byte for byte; each decoder checks the
//! Anchor account discriminator `sha256("account:<Name>")[..8]`.

use solana_sdk::pubkey::Pubkey;

use crate::DevPoolClientError;

pub const CONFIG_ACCOUNT_DISCRIMINATOR: [u8; 8] = [155, 12, 170, 224, 30, 250, 204, 130];
pub const VERIFIED_DEV_ACCOUNT_DISCRIMINATOR: [u8; 8] = [174, 93, 175, 17, 116, 150, 119, 238];
pub const DEV_POOL_ACCOUNT_DISCRIMINATOR: [u8; 8] = [180, 192, 158, 54, 84, 230, 78, 232];
pub const HOLDER_RECEIPT_ACCOUNT_DISCRIMINATOR: [u8; 8] = [120, 232, 206, 11, 239, 187, 169, 166];
pub const MILESTONE_PLAN_ACCOUNT_DISCRIMINATOR: [u8; 8] = [148, 177, 19, 251, 143, 101, 40, 156];
pub const DUMP_REPORT_ACCOUNT_DISCRIMINATOR: [u8; 8] = [4, 230, 253, 26, 38, 52, 128, 111];
pub const TREASURY_REGISTRATION_ACCOUNT_DISCRIMINATOR: [u8; 8] =
    [183, 240, 245, 78, 94, 105, 230, 26];

/// Little-endian cursor over an account body.
struct Reader<'a> {
    data: &'a [u8],
    off: usize,
}

impl<'a> Reader<'a> {
    fn open(data: &'a [u8], len: usize, disc: [u8; 8]) -> Result<Self, DevPoolClientError> {
        if data.len() < len {
            return Err(DevPoolClientError::AccountTooShort);
        }
        if data[..8] != disc {
            return Err(DevPoolClientError::WrongDiscriminator);
        }
        Ok(Self { data, off: 8 })
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let out: [u8; N] = self.data[self.off..self.off + N]
            .try_into()
            .expect("length checked");
        self.off += N;
        out
    }
    fn pubkey(&mut self) -> Pubkey {
        Pubkey::new_from_array(self.take::<32>())
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.take())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigAccount {
    pub admin: Pubkey,
    pub verifier: Pubkey,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
    pub min_verified_score: u16,
    pub bump: u8,
}

impl ConfigAccount {
    pub const LEN: usize = 8 + 32 * 3 + 2 + 2 + 1;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, CONFIG_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            admin: r.pubkey(),
            verifier: r.pubkey(),
            ecosystem_treasury: r.pubkey(),
            ecosystem_bps: r.u16(),
            min_verified_score: r.u16(),
            bump: r.u8(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreasuryRegistrationAccount {
    pub treasury: Pubkey,
    pub active: bool,
    pub bump: u8,
}

impl TreasuryRegistrationAccount {
    pub const LEN: usize = 8 + 32 + 1 + 1;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, TREASURY_REGISTRATION_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            treasury: r.pubkey(),
            active: r.bool(),
            bump: r.u8(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedDevAccount {
    pub dev: Pubkey,
    pub score: u16,
    pub verified_at: i64,
    pub expires_at: i64,
    pub revoked: bool,
    pub evidence_hash: [u8; 32],
    pub bump: u8,
}

impl VerifiedDevAccount {
    pub const LEN: usize = 8 + 32 + 2 + 8 + 8 + 1 + 32 + 1;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, VERIFIED_DEV_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            dev: r.pubkey(),
            score: r.u16(),
            verified_at: r.i64(),
            expires_at: r.i64(),
            revoked: r.bool(),
            evidence_hash: r.take::<32>(),
            bump: r.u8(),
        })
    }

    /// Whether this record lets the dev open a pool at `now` under `config`.
    pub fn can_launch(&self, now: i64, config: &ConfigAccount) -> bool {
        !self.revoked && self.expires_at > now && self.score >= config.min_verified_score
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevPoolAccount {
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
    pub holder_pool_total: u64,
    pub ecosystem_treasury: Pubkey,
    pub ecosystem_bps: u16,
    pub ecosystem_accrued: u64,
    pub ecosystem_swept: u64,
    pub vault_reserve: u64,
    /// Program-owned escrow holding the committed tokens.
    pub escrow: Pubkey,
    pub holder_root: [u8; 32],
    pub holder_root_total: u64,
    pub holder_root_seq: u32,
    /// Attached Meteora DBC pool, or the default key.
    pub dbc_pool: Pubkey,
    /// Committed tokens paid out of the escrow so far.
    pub released_tokens: u64,
    /// Holder root waiting out the 24h dispute window (zero when none).
    pub pending_root: [u8; 32],
    pub pending_root_total: u64,
    pub pending_root_at: i64,
}

impl DevPoolAccount {
    pub const LEN: usize = 8
        + 32
        + 32
        + 1
        + 1
        + 8
        + 8
        + 8
        + 2
        + 8
        + 8
        + 1
        + 8
        + 8
        + 8
        + 32
        + 2
        + 8
        + 8
        + 8
        + 32
        + 32
        + 8
        + 4
        + 32
        + 8
        + 32
        + 8
        + 8;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, DEV_POOL_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            mint: r.pubkey(),
            dev: r.pubkey(),
            bump: r.u8(),
            vault_bump: r.u8(),
            vesting_start: r.i64(),
            vesting_duration_secs: r.i64(),
            committed_lock_amount: r.u64(),
            allowed_sell_bps: r.u16(),
            total_deposited: r.u64(),
            claimed_lamports: r.u64(),
            forfeited: r.bool(),
            forfeited_at: r.i64(),
            holder_pool_lamports: r.u64(),
            holder_pool_total: r.u64(),
            ecosystem_treasury: r.pubkey(),
            ecosystem_bps: r.u16(),
            ecosystem_accrued: r.u64(),
            ecosystem_swept: r.u64(),
            vault_reserve: r.u64(),
            escrow: r.pubkey(),
            holder_root: r.take::<32>(),
            holder_root_total: r.u64(),
            holder_root_seq: r.u32(),
            dbc_pool: r.pubkey(),
            released_tokens: r.u64(),
            pending_root: r.take::<32>(),
            pending_root_total: r.u64(),
            pending_root_at: r.i64(),
        })
    }

    /// Ecosystem lamports accrued but not yet swept to the treasury.
    pub fn ecosystem_owed(&self) -> u64 {
        self.ecosystem_accrued.saturating_sub(self.ecosystem_swept)
    }

    /// Holder lamports credited but not yet covered by a posted root:
    /// when nonzero the keeper should post a fresh snapshot root.
    pub fn holder_unallocated(&self) -> u64 {
        self.holder_pool_total
            .saturating_sub(self.holder_root_total)
    }

    /// The dev's minimum committed token balance (mirrors the program's
    /// `math::floor_balance`).
    pub fn floor_balance(&self) -> u64 {
        let keep = 10_000u128.saturating_sub(u128::from(self.allowed_sell_bps));
        (u128::from(self.committed_lock_amount) * keep / 10_000) as u64
    }

    /// Committed tokens the dev may still take back with
    /// `release_tokens` (the sell tolerance minus what was released).
    pub fn release_allowance_left(&self) -> u64 {
        self.committed_lock_amount
            .saturating_sub(self.floor_balance())
            .saturating_sub(self.released_tokens)
    }

    /// The dev's vested fee lamports at `now` (mirrors the program's
    /// `math::vested_amount`; the clock stops at the forfeit time).
    pub fn vested_at(&self, now: i64) -> u64 {
        let now = if self.forfeited {
            self.forfeited_at
        } else {
            now
        };
        if self.vesting_duration_secs <= 0 {
            return self.total_deposited;
        }
        let elapsed = (now - self.vesting_start).clamp(0, self.vesting_duration_secs) as u128;
        (u128::from(self.total_deposited) * elapsed / self.vesting_duration_secs as u128) as u64
    }

    /// What `claim` would pay the dev at `now` (before the vault cap).
    pub fn dev_claimable_at(&self, now: i64) -> u64 {
        self.vested_at(now).saturating_sub(self.claimed_lamports)
    }

    /// Mirrors the program's `math::HOLDER_ROOT_DELAY_SECS` (golden vector).
    pub const HOLDER_ROOT_DELAY_SECS: i64 = 24 * 3600;

    pub fn has_pending_root(&self) -> bool {
        self.pending_root != [0; 32]
    }

    /// When the pending root becomes claimable, if one is pending.
    pub fn pending_root_activates_at(&self) -> Option<i64> {
        self.has_pending_root().then(|| {
            self.pending_root_at
                .saturating_add(Self::HOLDER_ROOT_DELAY_SECS)
        })
    }

    /// Committed tokens still held in the escrow.
    pub fn escrowed_tokens(&self) -> u64 {
        self.committed_lock_amount
            .saturating_sub(self.released_tokens)
    }

    /// Dev bucket lamports not yet claimed (ignores vesting).
    pub fn dev_unclaimed(&self) -> u64 {
        self.total_deposited.saturating_sub(self.claimed_lamports)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HolderReceiptAccount {
    pub pool: Pubkey,
    pub holder: Pubkey,
    pub claimed: u64,
    pub bump: u8,
}

impl HolderReceiptAccount {
    pub const LEN: usize = 8 + 32 + 32 + 8 + 1;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, HOLDER_RECEIPT_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            pool: r.pubkey(),
            holder: r.pubkey(),
            claimed: r.u64(),
            bump: r.u8(),
        })
    }
}

/// `MilestonePlan`: proof-of-shipping vesting for one pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MilestonePlanAccount {
    pub pool: Pubkey,
    pub gated_bps: u16,
    pub count: u8,
    pub attested_mask: u8,
    pub deadline: i64,
    pub plan_hash: [u8; 32],
    pub evidence: [[u8; 32]; 8],
    pub credited_to_holders: u64,
    pub bump: u8,
}

impl MilestonePlanAccount {
    pub const LEN: usize = 8 + 32 + 2 + 1 + 1 + 8 + 32 + 32 * 8 + 8 + 1;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, MILESTONE_PLAN_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            pool: r.pubkey(),
            gated_bps: r.u16(),
            count: r.u8(),
            attested_mask: r.u8(),
            deadline: r.i64(),
            plan_hash: r.take(),
            evidence: std::array::from_fn(|_| r.take()),
            credited_to_holders: r.u64(),
            bump: r.u8(),
        })
    }

    pub fn attested(&self) -> u8 {
        self.attested_mask.count_ones() as u8
    }

    pub fn is_attested(&self, index: u8) -> bool {
        index < 8 && self.attested_mask & (1 << index) != 0
    }
}

/// `DumpReport`: one open rug report per pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumpReportAccount {
    pub pool: Pubkey,
    pub reporter: Pubkey,
    pub evidence_hash: [u8; 32],
    pub filed_at: i64,
    pub status: u8,
    pub confirmed_at: i64,
    pub bounty_bps: u16,
    pub bump: u8,
}

impl DumpReportAccount {
    pub const LEN: usize = 8 + 32 + 32 + 32 + 8 + 1 + 8 + 2 + 1;
    pub const FILED: u8 = 0;
    pub const CONFIRMED: u8 = 1;
    pub const EXECUTED: u8 = 2;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        let mut r = Reader::open(data, Self::LEN, DUMP_REPORT_ACCOUNT_DISCRIMINATOR)?;
        Ok(Self {
            pool: r.pubkey(),
            reporter: r.pubkey(),
            evidence_hash: r.take(),
            filed_at: r.i64(),
            status: r.u8(),
            confirmed_at: r.i64(),
            bounty_bps: r.u16(),
            bump: r.u8(),
        })
    }

    pub fn status_name(&self) -> &'static str {
        match self.status {
            Self::FILED => "filed",
            Self::CONFIRMED => "confirmed",
            Self::EXECUTED => "executed",
            _ => "unknown",
        }
    }
}
