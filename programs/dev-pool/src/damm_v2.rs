//! Meteora DAMM v2 (cp-amm) interface, hand-encoded like `dbc.rs`: the
//! deployed program is called, nothing is forked. When a DBC pool
//! graduates, DBC creates the creator's LP position and sets the position
//! NFT's token-account authority to the DBC pool creator, which for a
//! verified launch is this program's `dbc-creator` PDA. That PDA can then
//! claim the position's trading fees here, and only here.
//! Layouts from `idls/damm_v2.json` (v0.2.5, `bytemuck` repr(C), no
//! padding): `Pool` 1112 bytes, `Position` 408 bytes incl. discriminator.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};

pub const DAMM_V2_PROGRAM_ID: Pubkey = pubkey!("cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG");
pub const POOL_AUTHORITY: Pubkey = pubkey!("HLnpSz9h2S4hiLQ43rnSD9XkcUThA7B8hQMKmDaiTLcC");

pub const POOL_DISCRIMINATOR: [u8; 8] = [241, 154, 109, 4, 17, 177, 109, 188];
pub const POSITION_DISCRIMINATOR: [u8; 8] = [170, 188, 143, 228, 122, 64, 247, 208];
pub const CLAIM_POSITION_FEE_DISCRIMINATOR: [u8; 8] = [180, 38, 154, 17, 133, 33, 162, 211];

pub const POOL_LEN: usize = 1112;
pub const POSITION_LEN: usize = 408;
pub(crate) const POOL_OFF_TOKEN_A_MINT: usize = 168;
pub(crate) const POOL_OFF_TOKEN_B_MINT: usize = 200;
pub(crate) const POOL_OFF_TOKEN_A_VAULT: usize = 232;
pub(crate) const POOL_OFF_TOKEN_B_VAULT: usize = 264;
pub(crate) const POSITION_OFF_POOL: usize = 8;
pub(crate) const POSITION_OFF_NFT_MINT: usize = 40;

pub struct PoolView {
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub token_a_vault: Pubkey,
    pub token_b_vault: Pubkey,
}

pub struct PositionView {
    pub pool: Pubkey,
    pub nft_mint: Pubkey,
}

fn key_at(data: &[u8], off: usize) -> Pubkey {
    Pubkey::new_from_array(data[off..off + 32].try_into().expect("32-byte slice"))
}

fn checked<'a>(
    info: &'a AccountInfo<'_>,
    len: usize,
    disc: &[u8; 8],
) -> Option<std::cell::Ref<'a, &'a mut [u8]>> {
    if *info.owner != DAMM_V2_PROGRAM_ID {
        return None;
    }
    let data = info.try_borrow_data().ok()?;
    (data.len() >= len && data[..8] == *disc).then_some(data)
}

pub fn read_pool(info: &AccountInfo<'_>) -> Option<PoolView> {
    let data = checked(info, POOL_LEN, &POOL_DISCRIMINATOR)?;
    Some(PoolView {
        token_a_mint: key_at(&data, POOL_OFF_TOKEN_A_MINT),
        token_b_mint: key_at(&data, POOL_OFF_TOKEN_B_MINT),
        token_a_vault: key_at(&data, POOL_OFF_TOKEN_A_VAULT),
        token_b_vault: key_at(&data, POOL_OFF_TOKEN_B_VAULT),
    })
}

pub fn read_position(info: &AccountInfo<'_>) -> Option<PositionView> {
    let data = checked(info, POSITION_LEN, &POSITION_DISCRIMINATOR)?;
    Some(PositionView {
        pool: key_at(&data, POSITION_OFF_POOL),
        nft_mint: key_at(&data, POSITION_OFF_NFT_MINT),
    })
}

pub fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &DAMM_V2_PROGRAM_ID).0
}

/// Account order from the IDL's `claim_position_fee` (no args).
pub struct ClaimPositionFeeAccounts {
    pub pool: Pubkey,
    pub position: Pubkey,
    pub token_a_account: Pubkey,
    pub token_b_account: Pubkey,
    pub token_a_vault: Pubkey,
    pub token_b_vault: Pubkey,
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub position_nft_account: Pubkey,
    pub signer: Pubkey,
    pub token_a_program: Pubkey,
    pub token_b_program: Pubkey,
    pub event_authority: Pubkey,
}

pub fn claim_position_fee_ix(a: &ClaimPositionFeeAccounts) -> Instruction {
    Instruction {
        program_id: DAMM_V2_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new_readonly(POOL_AUTHORITY, false),
            AccountMeta::new_readonly(a.pool, false),
            AccountMeta::new(a.position, false),
            AccountMeta::new(a.token_a_account, false),
            AccountMeta::new(a.token_b_account, false),
            AccountMeta::new(a.token_a_vault, false),
            AccountMeta::new(a.token_b_vault, false),
            AccountMeta::new_readonly(a.token_a_mint, false),
            AccountMeta::new_readonly(a.token_b_mint, false),
            AccountMeta::new_readonly(a.position_nft_account, false),
            AccountMeta::new_readonly(a.signer, true),
            AccountMeta::new_readonly(a.token_a_program, false),
            AccountMeta::new_readonly(a.token_b_program, false),
            AccountMeta::new_readonly(a.event_authority, false),
            AccountMeta::new_readonly(DAMM_V2_PROGRAM_ID, false),
        ],
        data: CLAIM_POSITION_FEE_DISCRIMINATOR.to_vec(),
    }
}
