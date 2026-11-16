//! PumpSwap (program [`crate::ids::PUMP_SWAP`]) `Pool` account decode —
//! pump.fun's own post-migration AMM. Field layout and discriminator are
//! taken verbatim from the real Anchor IDL published in the official npm
//! `@pump-fun/pump-swap-sdk` package (`src/idl/pump_amm.json`, version
//! 2.2.0, fetched 2026-11-17).

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::ByteCursor;

/// `sha256(b"account:Pool")[..8]`.
pub const POOL_DISCRIMINATOR: [u8; 8] = [241, 154, 109, 4, 17, 177, 109, 188];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapPool {
    pub pool_bump: u8,
    pub index: u16,
    pub creator: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub lp_mint: Pubkey,
    pub pool_base_token_account: Pubkey,
    pub pool_quote_token_account: Pubkey,
    /// True circulating LP supply, excluding burns/lock-ups — the IDL's
    /// own doc comment for this field.
    pub lp_supply: u64,
    pub coin_creator: Pubkey,
    pub is_mayhem_mode: bool,
    pub is_cashback_coin: bool,
    /// Zero for a non-boost pool (identical behavior to a legacy pool);
    /// the IDL's own doc comment for this field.
    pub virtual_quote_reserves: i128,
    pub creator_fee_bps: u64,
    pub can_edit_creator_fee: bool,
    pub is_holder_reward: bool,
    pub protocol_fees: u64,
    pub creator_fees: u64,
}

impl PumpSwapPool {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "PumpSwap Pool");
        let disc = cursor.discriminator()?;
        if disc != POOL_DISCRIMINATOR {
            return Err(DecodeError::DiscriminatorMismatch {
                what: "PumpSwap Pool",
                got: disc,
            });
        }
        Ok(Self {
            pool_bump: cursor.u8()?,
            index: cursor.u16()?,
            creator: cursor.pubkey("creator")?,
            base_mint: cursor.pubkey("base_mint")?,
            quote_mint: cursor.pubkey("quote_mint")?,
            lp_mint: cursor.pubkey("lp_mint")?,
            pool_base_token_account: cursor.pubkey("pool_base_token_account")?,
            pool_quote_token_account: cursor.pubkey("pool_quote_token_account")?,
            lp_supply: cursor.u64()?,
            coin_creator: cursor.pubkey("coin_creator")?,
            is_mayhem_mode: cursor.bool()?,
            is_cashback_coin: cursor.bool()?,
            virtual_quote_reserves: cursor.i128()?,
            creator_fee_bps: cursor.u64()?,
            can_edit_creator_fee: cursor.bool()?,
            is_holder_reward: cursor.bool()?,
            protocol_fees: cursor.u64()?,
            creator_fees: cursor.u64()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_bytes() -> Vec<u8> {
        let mut bytes = POOL_DISCRIMINATOR.to_vec();
        bytes.push(7); // pool_bump
        bytes.extend_from_slice(&3u16.to_le_bytes()); // index
        bytes.extend_from_slice(&[1u8; 32]); // creator
        bytes.extend_from_slice(&[2u8; 32]); // base_mint
        bytes.extend_from_slice(&[3u8; 32]); // quote_mint
        bytes.extend_from_slice(&[4u8; 32]); // lp_mint
        bytes.extend_from_slice(&[5u8; 32]); // pool_base_token_account
        bytes.extend_from_slice(&[6u8; 32]); // pool_quote_token_account
        bytes.extend_from_slice(&900_000u64.to_le_bytes()); // lp_supply
        bytes.extend_from_slice(&[7u8; 32]); // coin_creator
        bytes.push(0); // is_mayhem_mode
        bytes.push(1); // is_cashback_coin
        bytes.extend_from_slice(&0i128.to_le_bytes()); // virtual_quote_reserves
        bytes.extend_from_slice(&50u64.to_le_bytes()); // creator_fee_bps
        bytes.push(1); // can_edit_creator_fee
        bytes.push(0); // is_holder_reward
        bytes.extend_from_slice(&11u64.to_le_bytes()); // protocol_fees
        bytes.extend_from_slice(&22u64.to_le_bytes()); // creator_fees
        bytes
    }

    #[test]
    fn decodes_every_field_of_a_well_formed_pool() {
        let pool = PumpSwapPool::decode(&pool_bytes()).expect("decodes");
        assert_eq!(pool.pool_bump, 7);
        assert_eq!(pool.index, 3);
        assert_eq!(pool.base_mint.to_bytes(), [2u8; 32]);
        assert_eq!(pool.lp_supply, 900_000);
        assert!(pool.is_cashback_coin);
        assert!(!pool.is_mayhem_mode);
        assert_eq!(pool.creator_fee_bps, 50);
        assert_eq!(pool.protocol_fees, 11);
        assert_eq!(pool.creator_fees, 22);
    }

    #[test]
    fn a_truncated_pool_is_a_typed_error_not_a_panic() {
        let bytes = &pool_bytes()[..50];
        assert!(PumpSwapPool::decode(bytes).is_err());
    }

    #[test]
    fn a_wrong_discriminator_is_a_typed_mismatch() {
        let mut bytes = pool_bytes();
        bytes[0] ^= 0xFF;
        match PumpSwapPool::decode(&bytes) {
            Err(DecodeError::DiscriminatorMismatch { .. }) => {}
            other => panic!("expected mismatch, got {other:?}"),
        }
    }
}
