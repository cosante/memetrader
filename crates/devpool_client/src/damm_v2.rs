//! Client side of the DAMM v2 (graduated pool) harvest. Offsets mirror
//! `programs/dev-pool/src/damm_v2.rs` (from Meteora's `damm_v2.json` IDL,
//! v0.2.5, repr(C) without padding).

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::dbc::{associated_token_address, create_ata_idempotent, dbc_creator_pda, NATIVE_MINT};
use crate::pda::{dev_pool_pda, program_id, vault_pda, SPL_TOKEN_PROGRAM_ID};

pub const DAMM_V2_PROGRAM_ID: &str = "cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG";
pub const DAMM_V2_POOL_AUTHORITY: &str = "HLnpSz9h2S4hiLQ43rnSD9XkcUThA7B8hQMKmDaiTLcC";
pub const POOL_DISCRIMINATOR: [u8; 8] = [241, 154, 109, 4, 17, 177, 109, 188];
pub const POSITION_DISCRIMINATOR: [u8; 8] = [170, 188, 143, 228, 122, 64, 247, 208];
pub const HARVEST_DAMM_V2_FEES_DISCRIMINATOR: [u8; 8] = [129, 69, 241, 185, 255, 194, 76, 140];
pub const POOL_LEN: usize = 1112;
pub const POSITION_LEN: usize = 408;

fn key(s: &str) -> Pubkey {
    s.parse().expect("static program id")
}

pub fn damm_v2_program_id() -> Pubkey {
    key(DAMM_V2_PROGRAM_ID)
}

pub fn position_pda(nft_mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"position", nft_mint.as_ref()], &damm_v2_program_id()).0
}

pub fn position_nft_account_pda(nft_mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"position_nft_account", nft_mint.as_ref()],
        &damm_v2_program_id(),
    )
    .0
}

pub fn damm_v2_event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &damm_v2_program_id()).0
}

fn key_at(data: &[u8], off: usize) -> Option<Pubkey> {
    Pubkey::try_from(data.get(off..off + 32)?).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DammPoolView {
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub token_a_vault: Pubkey,
    pub token_b_vault: Pubkey,
}

impl DammPoolView {
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < POOL_LEN || data[..8] != POOL_DISCRIMINATOR {
            return None;
        }
        Some(Self {
            token_a_mint: key_at(data, 168)?,
            token_b_mint: key_at(data, 200)?,
            token_a_vault: key_at(data, 232)?,
            token_b_vault: key_at(data, 264)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DammPositionView {
    pub pool: Pubkey,
    pub nft_mint: Pubkey,
    /// Quote (token B) fee already settled into the position. Fees accrued
    /// since the last position update are not included, so this is a
    /// lower bound of what a claim pays.
    pub fee_b_pending: u64,
}

impl DammPositionView {
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < POSITION_LEN || data[..8] != POSITION_DISCRIMINATOR {
            return None;
        }
        Some(Self {
            pool: key_at(data, 8)?,
            nft_mint: key_at(data, 40)?,
            fee_b_pending: u64::from_le_bytes(data.get(144..152)?.try_into().ok()?),
        })
    }
}

/// Create the PDA's base ATA and temporary WSOL ATA, then
/// `harvest_damm_v2_fees` for the position minted as `nft_mint`.
pub fn build_harvest_damm_v2_fees(
    cranker: &Pubkey,
    mint: &Pubkey,
    damm_pool: &Pubkey,
    pool: &DammPoolView,
    nft_mint: &Pubkey,
    base_token_program: &Pubkey,
) -> Vec<Instruction> {
    let creator = dbc_creator_pda(mint).0;
    let wsol = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    vec![
        create_ata_idempotent(cranker, &creator, mint, base_token_program),
        create_ata_idempotent(cranker, &creator, &wsol, &spl),
        Instruction {
            program_id: program_id(),
            accounts: vec![
                AccountMeta::new(*cranker, true),
                AccountMeta::new(dev_pool_pda(mint).0, false),
                AccountMeta::new(vault_pda(mint).0, false),
                AccountMeta::new(creator, false),
                AccountMeta::new(
                    associated_token_address(&creator, mint, base_token_program),
                    false,
                ),
                AccountMeta::new(associated_token_address(&creator, &wsol, &spl), false),
                AccountMeta::new_readonly(*damm_pool, false),
                AccountMeta::new(position_pda(nft_mint), false),
                AccountMeta::new_readonly(position_nft_account_pda(nft_mint), false),
                AccountMeta::new_readonly(key(DAMM_V2_POOL_AUTHORITY), false),
                AccountMeta::new(pool.token_a_vault, false),
                AccountMeta::new(pool.token_b_vault, false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(wsol, false),
                AccountMeta::new_readonly(*base_token_program, false),
                AccountMeta::new_readonly(spl, false),
                AccountMeta::new_readonly(damm_v2_event_authority(), false),
                AccountMeta::new_readonly(damm_v2_program_id(), false),
                AccountMeta::new_readonly(system_program::id(), false),
            ],
            data: HARVEST_DAMM_V2_FEES_DISCRIMINATOR.to_vec(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pool_and_position_at_idl_offsets() {
        let (a, b, va, vb) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let mut pool = vec![0u8; POOL_LEN];
        pool[..8].copy_from_slice(&POOL_DISCRIMINATOR);
        for (off, k) in [(168, a), (200, b), (232, va), (264, vb)] {
            pool[off..off + 32].copy_from_slice(k.as_ref());
        }
        let v = DammPoolView::decode(&pool).unwrap();
        assert_eq!(
            (
                v.token_a_mint,
                v.token_b_mint,
                v.token_a_vault,
                v.token_b_vault
            ),
            (a, b, va, vb)
        );

        let mut pos = vec![0u8; POSITION_LEN];
        pos[..8].copy_from_slice(&POSITION_DISCRIMINATOR);
        pos[8..40].copy_from_slice(a.as_ref());
        pos[40..72].copy_from_slice(b.as_ref());
        pos[144..152].copy_from_slice(&7u64.to_le_bytes());
        let p = DammPositionView::decode(&pos).unwrap();
        assert_eq!((p.pool, p.nft_mint, p.fee_b_pending), (a, b, 7));
        assert!(DammPositionView::decode(&pool).is_none());
    }
}
