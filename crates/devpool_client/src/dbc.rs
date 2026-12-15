//! Client side of the Meteora DBC integration: PDAs, account helpers and
//! the two instructions (`attach_dbc_pool`, `harvest_dbc_fees`). Offsets
//! mirror `programs/dev-pool/src/dbc.rs`; the full `PoolState` layout is
//! 416 bytes after the discriminator (`const_assert` in Meteora's source).

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::pda::{dev_pool_pda, program_id, vault_pda, SPL_TOKEN_PROGRAM_ID};

pub const DBC_PROGRAM_ID: &str = "dbcij3LWUppWqq96dh6gJWwBifmcGfLSB5D4DuSMaqN";
pub const NATIVE_MINT: &str = "So11111111111111111111111111111111111111112";
pub const ATA_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

pub const VIRTUAL_POOL_DISCRIMINATOR: [u8; 8] = [213, 224, 5, 209, 98, 69, 119, 92];
pub const VIRTUAL_POOL_LEN: usize = 8 + 416;
pub(crate) const OFF_CREATOR: usize = 104;
pub(crate) const OFF_BASE_MINT: usize = 136;
pub(crate) const OFF_BASE_VAULT: usize = 168;
pub(crate) const OFF_QUOTE_VAULT: usize = 200;
pub(crate) const OFF_QUOTE_RESERVE: usize = 240;
pub(crate) const OFF_SQRT_PRICE: usize = 280;
pub(crate) const OFF_IS_MIGRATED: usize = 305;
pub(crate) const OFF_CREATOR_QUOTE_FEE: usize = 360;

pub const ATTACH_DBC_POOL_DISCRIMINATOR: [u8; 8] = [209, 183, 22, 5, 178, 108, 141, 240];
pub const HARVEST_DBC_FEES_DISCRIMINATOR: [u8; 8] = [149, 101, 61, 100, 127, 244, 26, 35];

fn key(s: &str) -> Pubkey {
    s.parse().expect("static program id")
}

pub fn dbc_program_id() -> Pubkey {
    key(DBC_PROGRAM_ID)
}

/// The PDA that must hold the DBC pool's creator role.
pub fn dbc_creator_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dbc-creator", mint.as_ref()], &program_id())
}

pub fn dbc_pool_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"pool_authority"], &dbc_program_id()).0
}

pub fn dbc_event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &dbc_program_id()).0
}

pub fn associated_token_address(owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &key(ATA_PROGRAM_ID),
    )
    .0
}

/// `CreateIdempotent` on the associated token account program.
pub fn create_ata_idempotent(
    payer: &Pubkey,
    owner: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Instruction {
    Instruction {
        program_id: key(ATA_PROGRAM_ID),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(associated_token_address(owner, mint, token_program), false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new_readonly(*token_program, false),
        ],
        data: vec![1],
    }
}

/// The fields the keeper and the app read from a DBC `VirtualPool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbcPoolView {
    pub creator: Pubkey,
    pub base_mint: Pubkey,
    pub base_vault: Pubkey,
    pub quote_vault: Pubkey,
    /// SOL (lamports) claimable by the creator right now.
    pub creator_quote_fee: u64,
    /// Graduated to DAMM v2: creator fees now come from the LP position.
    pub is_migrated: bool,
    pub config: Pubkey,
    /// SOL (lamports) raised on the curve so far.
    pub quote_reserve: u64,
    /// Q64.64 square root of the price in lamports per raw token unit.
    pub sqrt_price: u128,
}

impl DbcPoolView {
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < VIRTUAL_POOL_LEN || data[..8] != VIRTUAL_POOL_DISCRIMINATOR {
            return None;
        }
        let k = |o: usize| Pubkey::try_from(&data[o..o + 32]).ok();
        Some(Self {
            creator: k(OFF_CREATOR)?,
            base_mint: k(OFF_BASE_MINT)?,
            base_vault: k(OFF_BASE_VAULT)?,
            quote_vault: k(OFF_QUOTE_VAULT)?,
            creator_quote_fee: u64::from_le_bytes(
                data[OFF_CREATOR_QUOTE_FEE..OFF_CREATOR_QUOTE_FEE + 8]
                    .try_into()
                    .ok()?,
            ),
            is_migrated: data[OFF_IS_MIGRATED] != 0,
            config: k(8 + 64)?,
            quote_reserve: u64::from_le_bytes(
                data[OFF_QUOTE_RESERVE..OFF_QUOTE_RESERVE + 8]
                    .try_into()
                    .ok()?,
            ),
            sqrt_price: u128::from_le_bytes(
                data[OFF_SQRT_PRICE..OFF_SQRT_PRICE + 16].try_into().ok()?,
            ),
        })
    }

    /// Price of one whole token in SOL, for `decimals`.
    pub fn price_sol(&self, decimals: u8) -> f64 {
        let s = self.sqrt_price as f64 / 2f64.powi(64);
        s * s * 10f64.powi(i32::from(decimals)) / 1e9
    }
}

pub fn build_attach_dbc_pool(mint: &Pubkey, dbc_pool: &Pubkey) -> Instruction {
    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new_readonly(*dbc_pool, false),
            AccountMeta::new_readonly(dbc_creator_pda(mint).0, false),
        ],
        data: ATTACH_DBC_POOL_DISCRIMINATOR.to_vec(),
    }
}

/// The full harvest transaction body: create the creator PDA's base ATA
/// (kept) and WSOL ATA (closed by the program, rent refunded), then
/// `harvest_dbc_fees`. `base_token_program` is Token or Token-2022.
pub fn build_harvest_dbc_fees(
    cranker: &Pubkey,
    mint: &Pubkey,
    dbc_pool: &Pubkey,
    view: &DbcPoolView,
    base_token_program: &Pubkey,
) -> Vec<Instruction> {
    let creator = dbc_creator_pda(mint).0;
    let wsol = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let base_ata = associated_token_address(&creator, mint, base_token_program);
    let quote_ata = associated_token_address(&creator, &wsol, &spl);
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
                AccountMeta::new(base_ata, false),
                AccountMeta::new(quote_ata, false),
                AccountMeta::new(*dbc_pool, false),
                AccountMeta::new_readonly(dbc_pool_authority(), false),
                AccountMeta::new(view.base_vault, false),
                AccountMeta::new(view.quote_vault, false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(wsol, false),
                AccountMeta::new_readonly(*base_token_program, false),
                AccountMeta::new_readonly(spl, false),
                AccountMeta::new_readonly(dbc_event_authority(), false),
                AccountMeta::new_readonly(dbc_program_id(), false),
                AccountMeta::new_readonly(system_program::id(), false),
            ],
            data: HARVEST_DBC_FEES_DISCRIMINATOR.to_vec(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_fields_at_meteora_offsets() {
        let mut data = vec![0u8; VIRTUAL_POOL_LEN];
        data[..8].copy_from_slice(&VIRTUAL_POOL_DISCRIMINATOR);
        let (creator, mint) = (Pubkey::new_unique(), Pubkey::new_unique());
        data[OFF_CREATOR..OFF_CREATOR + 32].copy_from_slice(creator.as_ref());
        data[OFF_BASE_MINT..OFF_BASE_MINT + 32].copy_from_slice(mint.as_ref());
        data[OFF_CREATOR_QUOTE_FEE..OFF_CREATOR_QUOTE_FEE + 8]
            .copy_from_slice(&5_000_000u64.to_le_bytes());
        let v = DbcPoolView::decode(&data).unwrap();
        assert_eq!(
            (v.creator, v.base_mint, v.creator_quote_fee),
            (creator, mint, 5_000_000)
        );
        assert!(DbcPoolView::decode(&data[..100]).is_none());
    }
}
