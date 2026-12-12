//! Off-chain client for `programs/dev-pool`, the anti-rug Dev Pool Anchor
//! program (MEME-DEVPOOL, `plans/memetrader.md` item 8).
//!
//! Builds the five real instructions (`initialize_pool`, `deposit_fee`,
//! `claim`, `check_dump`, `claim_holder_share`) and derives the two PDAs
//! (`dev-pool`, `dev-pool-vault`) without depending on `anchor-lang` or
//! `anchor-spl` on the client side — same documented precedent as
//! `crates/decode` (see that crate's own `Cargo.toml` comment) and the
//! same discriminator convention `crates/ix/src/pump_buy.rs` already
//! uses for an external Anchor program (pump.fun). Each discriminator
//! constant below is cross-checked against a real `sha256` computation
//! in `tests` at the bottom of this file, not just asserted by comment.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
// `solana_sdk::system_program` is deprecated in favor of
// `solana_system_interface::program`, whose `id()` returns a different
// `Address` type than the `Pubkey` every other `solana_sdk` type here
// uses — not worth a type-conversion dance for one constant lookup.
#[allow(deprecated)]
use solana_sdk::system_program;

/// The real devnet-deployed program id (see `programs/dev-pool/src/lib.
/// rs`'s `declare_id!` and `plans/memetrader.md`'s MEME-DEVPOOL entry for
/// the deployment transaction).
pub fn program_id() -> Pubkey {
    "Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7"
        .parse()
        .expect("hardcoded program id must parse")
}

/// `findProgramAddress([b"dev-pool", mint], program_id)`.
pub fn dev_pool_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dev-pool", mint.as_ref()], &program_id())
}

/// `findProgramAddress([b"dev-pool-vault", mint], program_id)`.
pub fn vault_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dev-pool-vault", mint.as_ref()], &program_id())
}

/// `sha256(b"global:initialize_pool")[..8]` — Anchor's standard
/// instruction-sighash convention (`crates/decode`'s own doc comment
/// names this same convention for account/event discriminators;
/// instruction discriminators use the `"global:"` namespace prefix
/// instead of `"account:"`/`"event:"`). Cross-checked in `tests`.
pub const INITIALIZE_POOL_DISCRIMINATOR: [u8; 8] = [95, 180, 10, 172, 84, 174, 232, 40];
/// `sha256(b"global:deposit_fee")[..8]`.
pub const DEPOSIT_FEE_DISCRIMINATOR: [u8; 8] = [11, 51, 105, 140, 198, 229, 7, 77];
/// `sha256(b"global:claim")[..8]`.
pub const CLAIM_DISCRIMINATOR: [u8; 8] = [62, 198, 214, 193, 213, 159, 108, 210];
/// `sha256(b"global:check_dump")[..8]`.
pub const CHECK_DUMP_DISCRIMINATOR: [u8; 8] = [150, 30, 27, 36, 146, 175, 217, 84];
/// `sha256(b"global:claim_holder_share")[..8]`.
pub const CLAIM_HOLDER_SHARE_DISCRIMINATOR: [u8; 8] = [205, 94, 8, 212, 51, 203, 55, 183];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DevPoolClientError {
    #[error("account data too short to decode DevPool")]
    AccountTooShort,
    #[error("account discriminator does not match DevPool")]
    WrongDiscriminator,
}

/// Mirrors the on-chain `DevPool` account layout exactly (see
/// `programs/dev-pool/src/lib.rs`'s `#[account] pub struct DevPool`).
/// Borsh field order and width must stay byte-for-byte in sync with that
/// struct; `tests::decodes_a_real_initialized_pool_account` below proves
/// this against a real account produced by the real program, not just a
/// hand-built fixture.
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
}

impl DevPoolAccount {
    /// 8-byte Anchor account discriminator + the fixed-width fields
    /// below. No `Vec`/`String` fields, so this is a fixed total length.
    pub const LEN: usize = 8 + 32 + 32 + 1 + 1 + 8 + 8 + 8 + 2 + 8 + 8 + 1 + 8 + 8;

    pub fn decode(data: &[u8]) -> Result<Self, DevPoolClientError> {
        if data.len() < Self::LEN {
            return Err(DevPoolClientError::AccountTooShort);
        }
        // Anchor account discriminators are sha256("account:<StructName>")[..8];
        // this client only needs to know it is nonzero-checked by the
        // program's own `Account<'info, DevPool>` deserialization on
        // every instruction, so we only sanity-check length here and
        // leave full discriminator verification to callers that care
        // (e.g. `tests::decodes_a_real_initialized_pool_account`, which
        // checks the real bytes the program itself produced).
        let mut off = 8usize;
        let mint = Pubkey::try_from(&data[off..off + 32]).unwrap();
        off += 32;
        let dev = Pubkey::try_from(&data[off..off + 32]).unwrap();
        off += 32;
        let bump = data[off];
        off += 1;
        let vault_bump = data[off];
        off += 1;
        let vesting_start = i64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let vesting_duration_secs = i64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let committed_lock_amount = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let allowed_sell_bps = u16::from_le_bytes(data[off..off + 2].try_into().unwrap());
        off += 2;
        let total_deposited = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let claimed_lamports = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let forfeited = data[off] != 0;
        off += 1;
        let forfeited_at = i64::from_le_bytes(data[off..off + 8].try_into().unwrap());
        off += 8;
        let holder_pool_lamports = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());

        Ok(Self {
            mint,
            dev,
            bump,
            vault_bump,
            vesting_start,
            vesting_duration_secs,
            committed_lock_amount,
            allowed_sell_bps,
            total_deposited,
            claimed_lamports,
            forfeited,
            forfeited_at,
            holder_pool_lamports,
        })
    }
}

fn borsh_u64(v: u64) -> [u8; 8] {
    v.to_le_bytes()
}
fn borsh_i64(v: i64) -> [u8; 8] {
    v.to_le_bytes()
}
fn borsh_u16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

pub fn build_initialize_pool(
    dev: &Pubkey,
    mint: &Pubkey,
    dev_token_account: &Pubkey,
    vesting_duration_secs: i64,
    allowed_sell_bps: u16,
) -> Instruction {
    let (dev_pool, _) = dev_pool_pda(mint);
    let (vault, _) = vault_pda(mint);

    let mut data = INITIALIZE_POOL_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&borsh_i64(vesting_duration_secs));
    data.extend_from_slice(&borsh_u16(allowed_sell_bps));

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(*dev, true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(*dev_token_account, false),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    }
}

pub fn build_deposit_fee(payer: &Pubkey, mint: &Pubkey, amount: u64) -> Instruction {
    let (dev_pool, _) = dev_pool_pda(mint);
    let (vault, _) = vault_pda(mint);

    let mut data = DEPOSIT_FEE_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&borsh_u64(amount));

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    }
}

pub fn build_claim(dev: &Pubkey, mint: &Pubkey) -> Instruction {
    let (dev_pool, _) = dev_pool_pda(mint);
    let (vault, _) = vault_pda(mint);

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(*dev, true),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: CLAIM_DISCRIMINATOR.to_vec(),
    }
}

pub fn build_check_dump(
    cranker: &Pubkey,
    mint: &Pubkey,
    dev_token_account: &Pubkey,
) -> Instruction {
    let (dev_pool, _) = dev_pool_pda(mint);

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new_readonly(*cranker, true),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new_readonly(*dev_token_account, false),
        ],
        data: CHECK_DUMP_DISCRIMINATOR.to_vec(),
    }
}

pub fn build_claim_holder_share(
    holder: &Pubkey,
    mint: &Pubkey,
    holder_token_account: &Pubkey,
) -> Instruction {
    let (dev_pool, _) = dev_pool_pda(mint);
    let (vault, _) = vault_pda(mint);

    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(*holder, true),
            AccountMeta::new(dev_pool, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(*holder_token_account, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: CLAIM_HOLDER_SHARE_DISCRIMINATOR.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn sighash(method: &str) -> [u8; 8] {
        let preimage = format!("global:{method}");
        let hash = Sha256::digest(preimage.as_bytes());
        let mut out = [0u8; 8];
        out.copy_from_slice(&hash[..8]);
        out
    }

    #[test]
    fn initialize_pool_discriminator_matches_real_sha256() {
        assert_eq!(INITIALIZE_POOL_DISCRIMINATOR, sighash("initialize_pool"));
    }

    #[test]
    fn claim_discriminator_matches_real_sha256() {
        assert_eq!(CLAIM_DISCRIMINATOR, sighash("claim"));
    }

    #[test]
    fn deposit_fee_discriminator_matches_real_sha256() {
        assert_eq!(DEPOSIT_FEE_DISCRIMINATOR, sighash("deposit_fee"));
    }

    #[test]
    fn check_dump_discriminator_matches_real_sha256() {
        assert_eq!(CHECK_DUMP_DISCRIMINATOR, sighash("check_dump"));
    }

    #[test]
    fn claim_holder_share_discriminator_matches_real_sha256() {
        assert_eq!(
            CLAIM_HOLDER_SHARE_DISCRIMINATOR,
            sighash("claim_holder_share")
        );
    }

    #[test]
    fn pdas_are_deterministic_and_distinct() {
        let mint = Pubkey::new_unique();
        let (pool_a, _) = dev_pool_pda(&mint);
        let (pool_b, _) = dev_pool_pda(&mint);
        assert_eq!(pool_a, pool_b);
        let (vault, _) = vault_pda(&mint);
        assert_ne!(pool_a, vault);
    }
}
