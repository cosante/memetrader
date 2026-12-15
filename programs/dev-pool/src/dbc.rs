//! Meteora Dynamic Bonding Curve (DBC) interface, hand-encoded: the DBC
//! program is used as deployed (it is not forked; its licence is
//! non-commercial), so this module carries only its program id, the
//! byte offsets this program reads from a `VirtualPool`, and the
//! `claim_creator_trading_fee` instruction encoding.
//! Source: github.com/MeteoraAg/dynamic-bonding-curve,
//! `state/virtual_pool.rs` (`PoolState`, 416 bytes, zero-copy) and
//! `instructions/creator/ix_claim_creator_trading_fee.rs`.
//!
//! How a verified launch uses it: Superteam owns the DBC partner config,
//! so the partner fee is paid to Superteam by Meteora directly. The pool's
//! creator role is handed to this program's `dbc-creator` PDA, which only
//! this program can sign for and which it never transfers onward, so the
//! dev's creator fees reach the dev only through vesting and forfeit.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};

pub const DBC_PROGRAM_ID: Pubkey = pubkey!("dbcij3LWUppWqq96dh6gJWwBifmcGfLSB5D4DuSMaqN");
pub const NATIVE_MINT: Pubkey = pubkey!("So11111111111111111111111111111111111111112");

pub const VIRTUAL_POOL_DISCRIMINATOR: [u8; 8] = [213, 224, 5, 209, 98, 69, 119, 92];
pub const CLAIM_CREATOR_TRADING_FEE_DISCRIMINATOR: [u8; 8] = [82, 220, 250, 189, 3, 85, 107, 45];

/// 8-byte discriminator + `PoolState` (416 bytes).
pub const VIRTUAL_POOL_LEN: usize = 8 + 416;
// Offsets into the account data (discriminator included). PoolState
// starts with a 64-byte VolatilityTracker, then five pubkeys.
pub const OFF_CREATOR: usize = 8 + 64 + 32;
pub const OFF_BASE_MINT: usize = OFF_CREATOR + 32;
pub const OFF_BASE_VAULT: usize = OFF_BASE_MINT + 32;
pub const OFF_QUOTE_VAULT: usize = OFF_BASE_VAULT + 32;

pub const CREATOR_SEED: &[u8] = b"dbc-creator";

/// The fields this program needs from a DBC `VirtualPool`.
pub struct DbcPoolView {
    pub creator: Pubkey,
    pub base_mint: Pubkey,
    pub base_vault: Pubkey,
    pub quote_vault: Pubkey,
}

fn key_at(data: &[u8], off: usize) -> Pubkey {
    Pubkey::new_from_array(data[off..off + 32].try_into().expect("32-byte slice"))
}

/// Reads a DBC pool, checking owner, size and discriminator.
pub fn read_pool(info: &AccountInfo<'_>) -> Option<DbcPoolView> {
    if *info.owner != DBC_PROGRAM_ID {
        return None;
    }
    let data = info.try_borrow_data().ok()?;
    if data.len() < VIRTUAL_POOL_LEN || data[..8] != VIRTUAL_POOL_DISCRIMINATOR {
        return None;
    }
    Some(DbcPoolView {
        creator: key_at(&data, OFF_CREATOR),
        base_mint: key_at(&data, OFF_BASE_MINT),
        base_vault: key_at(&data, OFF_BASE_VAULT),
        quote_vault: key_at(&data, OFF_QUOTE_VAULT),
    })
}

pub fn pool_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"pool_authority"], &DBC_PROGRAM_ID).0
}

pub fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &DBC_PROGRAM_ID).0
}

/// Account order follows `ClaimCreatorTradingFeesCtx` plus the two
/// `#[event_cpi]` accounts at the end.
pub struct ClaimCreatorFeeAccounts {
    pub pool_authority: Pubkey,
    pub pool: Pubkey,
    pub token_a_account: Pubkey,
    pub token_b_account: Pubkey,
    pub base_vault: Pubkey,
    pub quote_vault: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub creator: Pubkey,
    pub token_base_program: Pubkey,
    pub token_quote_program: Pubkey,
    pub event_authority: Pubkey,
}

pub fn claim_creator_trading_fee_ix(
    a: &ClaimCreatorFeeAccounts,
    max_base_amount: u64,
    max_quote_amount: u64,
) -> Instruction {
    let mut data = CLAIM_CREATOR_TRADING_FEE_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&max_base_amount.to_le_bytes());
    data.extend_from_slice(&max_quote_amount.to_le_bytes());
    Instruction {
        program_id: DBC_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new_readonly(a.pool_authority, false),
            AccountMeta::new(a.pool, false),
            AccountMeta::new(a.token_a_account, false),
            AccountMeta::new(a.token_b_account, false),
            AccountMeta::new(a.base_vault, false),
            AccountMeta::new(a.quote_vault, false),
            AccountMeta::new_readonly(a.base_mint, false),
            AccountMeta::new_readonly(a.quote_mint, false),
            AccountMeta::new_readonly(a.creator, true),
            AccountMeta::new_readonly(a.token_base_program, false),
            AccountMeta::new_readonly(a.token_quote_program, false),
            AccountMeta::new_readonly(a.event_authority, false),
            AccountMeta::new_readonly(DBC_PROGRAM_ID, false),
        ],
        data,
    }
}
