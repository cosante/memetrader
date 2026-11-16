//! Raydium AMM/CLMM/LaunchLab pool decode. Field layouts are taken
//! verbatim from `@raydium-io/raydium-sdk-v2` (version 0.2.85-alpha,
//! fetched 2026-11-17): `src/raydium/liquidity/layout.ts`
//! (`liquidityStateV4Layout`), `src/raydium/cpmm/layout.ts`
//! (`CpmmPoolInfoLayout`), and `src/raydium/launchpad/layout.ts`
//! (`LaunchpadPool`) — the same package every Raydium-integrating bot in
//! the ecosystem uses to decode these exact accounts.
//!
//! AMM V4 is a native, pre-Anchor program: its pool account has no 8-byte
//! discriminator and is read starting at byte 0. CPMM and LaunchLab are
//! Anchor programs; this module skips their leading 8 bytes as "an Anchor
//! discriminator" without checking its exact value against a verified
//! on-chain struct name (unlike pump.fun/PumpSwap/Meteora below, no public
//! IDL for these two accounts' literal Rust struct name was found during
//! this task — see `README.md`), so dispatch for these two relies only on
//! the pool's owning program id, not a discriminator match.
//!
//! **Raydium CLMM is a known, named gap, not a stub:** [`decode_clmm`]
//! always returns [`crate::error::DecodeError::UnsupportedVariant`]. Its
//! pool state carries nested reward-info arrays and a tick-array
//! relationship whose exact byte layout was not verified to the same
//! confidence as the three variants below within this task's budget —
//! shipping a guessed layout for a trading bot would be worse than not
//! decoding it at all. `tests/unknown_program.rs`-style coverage for this
//! path lives in this module's own tests.

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::ByteCursor;

/// The 32 `u64` AMM-V4-specific config/accounting fields that precede the
/// swap amounts and vault/mint pubkeys — named to match
/// `liquidityStateV4Layout` field-for-field so a diff against a future
/// SDK refresh is mechanical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmmV4Config {
    pub status: u64,
    pub nonce: u64,
    pub max_order: u64,
    pub depth: u64,
    pub base_decimal: u64,
    pub quote_decimal: u64,
    pub state: u64,
    pub reset_flag: u64,
    pub min_size: u64,
    pub vol_max_cut_ratio: u64,
    pub amount_wave_ratio: u64,
    pub base_lot_size: u64,
    pub quote_lot_size: u64,
    pub min_price_multiplier: u64,
    pub max_price_multiplier: u64,
    pub system_decimal_value: u64,
    pub min_separate_numerator: u64,
    pub min_separate_denominator: u64,
    pub trade_fee_numerator: u64,
    pub trade_fee_denominator: u64,
    pub pnl_numerator: u64,
    pub pnl_denominator: u64,
    pub swap_fee_numerator: u64,
    pub swap_fee_denominator: u64,
    pub base_need_take_pnl: u64,
    pub quote_need_take_pnl: u64,
    pub quote_total_pnl: u64,
    pub base_total_pnl: u64,
    pub pool_open_time: u64,
    pub punish_pc_amount: u64,
    pub punish_coin_amount: u64,
    pub orderbook_to_init_time: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmmV4Pool {
    pub config: AmmV4Config,
    pub swap_base_in_amount: u128,
    pub swap_quote_out_amount: u128,
    pub swap_base_to_quote_fee: u64,
    pub swap_quote_in_amount: u128,
    pub swap_base_out_amount: u128,
    pub swap_quote_to_base_fee: u64,
    pub base_vault: Pubkey,
    pub quote_vault: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub lp_mint: Pubkey,
    pub open_orders: Pubkey,
    pub market_id: Pubkey,
    pub market_program_id: Pubkey,
    pub target_orders: Pubkey,
    pub withdraw_queue: Pubkey,
    pub lp_vault: Pubkey,
    pub owner: Pubkey,
    /// "True circulating supply without lock up" — `layout.ts`'s own
    /// comment for this field.
    pub lp_reserve: u64,
}

impl AmmV4Pool {
    /// `liquidityStateV4Layout` is exactly 752 bytes (32 `u64` config
    /// fields + 4 `u128` + 2 `u64` swap amounts + 12 pubkeys + `lpReserve`
    /// + a trailing 24-byte `padding` this crate does not surface).
    pub const LEN: usize = 752;

    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Raydium AmmV4Pool");
        let config = AmmV4Config {
            status: cursor.u64()?,
            nonce: cursor.u64()?,
            max_order: cursor.u64()?,
            depth: cursor.u64()?,
            base_decimal: cursor.u64()?,
            quote_decimal: cursor.u64()?,
            state: cursor.u64()?,
            reset_flag: cursor.u64()?,
            min_size: cursor.u64()?,
            vol_max_cut_ratio: cursor.u64()?,
            amount_wave_ratio: cursor.u64()?,
            base_lot_size: cursor.u64()?,
            quote_lot_size: cursor.u64()?,
            min_price_multiplier: cursor.u64()?,
            max_price_multiplier: cursor.u64()?,
            system_decimal_value: cursor.u64()?,
            min_separate_numerator: cursor.u64()?,
            min_separate_denominator: cursor.u64()?,
            trade_fee_numerator: cursor.u64()?,
            trade_fee_denominator: cursor.u64()?,
            pnl_numerator: cursor.u64()?,
            pnl_denominator: cursor.u64()?,
            swap_fee_numerator: cursor.u64()?,
            swap_fee_denominator: cursor.u64()?,
            base_need_take_pnl: cursor.u64()?,
            quote_need_take_pnl: cursor.u64()?,
            quote_total_pnl: cursor.u64()?,
            base_total_pnl: cursor.u64()?,
            pool_open_time: cursor.u64()?,
            punish_pc_amount: cursor.u64()?,
            punish_coin_amount: cursor.u64()?,
            orderbook_to_init_time: cursor.u64()?,
        };
        Ok(Self {
            config,
            swap_base_in_amount: cursor.u128()?,
            swap_quote_out_amount: cursor.u128()?,
            swap_base_to_quote_fee: cursor.u64()?,
            swap_quote_in_amount: cursor.u128()?,
            swap_base_out_amount: cursor.u128()?,
            swap_quote_to_base_fee: cursor.u64()?,
            base_vault: cursor.pubkey("base_vault")?,
            quote_vault: cursor.pubkey("quote_vault")?,
            base_mint: cursor.pubkey("base_mint")?,
            quote_mint: cursor.pubkey("quote_mint")?,
            lp_mint: cursor.pubkey("lp_mint")?,
            open_orders: cursor.pubkey("open_orders")?,
            market_id: cursor.pubkey("market_id")?,
            market_program_id: cursor.pubkey("market_program_id")?,
            target_orders: cursor.pubkey("target_orders")?,
            withdraw_queue: cursor.pubkey("withdraw_queue")?,
            lp_vault: cursor.pubkey("lp_vault")?,
            owner: cursor.pubkey("owner")?,
            lp_reserve: cursor.u64()?,
        })
    }
}

/// Raydium CPMM `PoolState` (the newer, Anchor-based constant-product
/// AMM). See this module's doc comment for why the leading 8 bytes are
/// skipped, not discriminator-checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpmmPool {
    pub config_id: Pubkey,
    pub pool_creator: Pubkey,
    pub vault_a: Pubkey,
    pub vault_b: Pubkey,
    pub mint_lp: Pubkey,
    pub mint_a: Pubkey,
    pub mint_b: Pubkey,
    pub mint_program_a: Pubkey,
    pub mint_program_b: Pubkey,
    pub observation_id: Pubkey,
    pub bump: u8,
    pub status: u8,
    pub lp_decimals: u8,
    pub mint_decimal_a: u8,
    pub mint_decimal_b: u8,
    pub lp_amount: u64,
    pub protocol_fees_mint_a: u64,
    pub protocol_fees_mint_b: u64,
    pub fund_fees_mint_a: u64,
    pub fund_fees_mint_b: u64,
    pub open_time: u64,
    pub epoch: u64,
}

impl CpmmPool {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Raydium CpmmPool");
        cursor.skip(8)?; // Anchor discriminator — not verified, see module docs.
        Ok(Self {
            config_id: cursor.pubkey("config_id")?,
            pool_creator: cursor.pubkey("pool_creator")?,
            vault_a: cursor.pubkey("vault_a")?,
            vault_b: cursor.pubkey("vault_b")?,
            mint_lp: cursor.pubkey("mint_lp")?,
            mint_a: cursor.pubkey("mint_a")?,
            mint_b: cursor.pubkey("mint_b")?,
            mint_program_a: cursor.pubkey("mint_program_a")?,
            mint_program_b: cursor.pubkey("mint_program_b")?,
            observation_id: cursor.pubkey("observation_id")?,
            bump: cursor.u8()?,
            status: cursor.u8()?,
            lp_decimals: cursor.u8()?,
            mint_decimal_a: cursor.u8()?,
            mint_decimal_b: cursor.u8()?,
            lp_amount: cursor.u64()?,
            protocol_fees_mint_a: cursor.u64()?,
            protocol_fees_mint_b: cursor.u64()?,
            fund_fees_mint_a: cursor.u64()?,
            fund_fees_mint_b: cursor.u64()?,
            open_time: cursor.u64()?,
            epoch: cursor.u64()?,
            // `feeOn`/`enableCreatorFee`/the rest of `CpmmPoolInfoLayout`'s
            // trailing padding/creator-fee fields are real but not surfaced
            // yet — nothing past `epoch` is needed for this crate's first
            // trading use (pool identity + reserves live in the vault
            // token accounts, not in this struct).
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VestingSchedule {
    pub total_locked_amount: u64,
    pub cliff_period: u64,
    pub unlock_period: u64,
    pub start_time: u64,
    pub total_allocated_share: u64,
}

/// Raydium LaunchLab `PoolState` (Raydium's own pump.fun-style bonding
/// curve). See this module's doc comment for why the leading 8 bytes are
/// skipped, not discriminator-checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchpadPool {
    pub epoch: u64,
    pub bump: u8,
    pub status: u8,
    pub mint_decimals_a: u8,
    pub mint_decimals_b: u8,
    pub migrate_type: u8,
    pub supply: u64,
    pub total_sell_a: u64,
    pub virtual_a: u64,
    pub virtual_b: u64,
    pub real_a: u64,
    pub real_b: u64,
    pub total_fund_raising_b: u64,
    pub protocol_fee: u64,
    pub platform_fee: u64,
    pub migrate_fee: u64,
    pub vesting_schedule: VestingSchedule,
    pub config_id: Pubkey,
    pub platform_id: Pubkey,
    pub mint_a: Pubkey,
    pub mint_b: Pubkey,
    pub vault_a: Pubkey,
    pub vault_b: Pubkey,
    pub creator: Pubkey,
}

impl LaunchpadPool {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Raydium LaunchpadPool");
        cursor.skip(8)?; // Anchor discriminator — not verified, see module docs.
        Ok(Self {
            epoch: cursor.u64()?,
            bump: cursor.u8()?,
            status: cursor.u8()?,
            mint_decimals_a: cursor.u8()?,
            mint_decimals_b: cursor.u8()?,
            migrate_type: cursor.u8()?,
            supply: cursor.u64()?,
            total_sell_a: cursor.u64()?,
            virtual_a: cursor.u64()?,
            virtual_b: cursor.u64()?,
            real_a: cursor.u64()?,
            real_b: cursor.u64()?,
            total_fund_raising_b: cursor.u64()?,
            protocol_fee: cursor.u64()?,
            platform_fee: cursor.u64()?,
            migrate_fee: cursor.u64()?,
            vesting_schedule: VestingSchedule {
                total_locked_amount: cursor.u64()?,
                cliff_period: cursor.u64()?,
                unlock_period: cursor.u64()?,
                start_time: cursor.u64()?,
                total_allocated_share: cursor.u64()?,
            },
            config_id: cursor.pubkey("config_id")?,
            platform_id: cursor.pubkey("platform_id")?,
            mint_a: cursor.pubkey("mint_a")?,
            mint_b: cursor.pubkey("mint_b")?,
            vault_a: cursor.pubkey("vault_a")?,
            vault_b: cursor.pubkey("vault_b")?,
            creator: cursor.pubkey("creator")?,
        })
    }
}

/// Any decoded Raydium pool, tagged by which program/curve family it came
/// from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RaydiumPool {
    /// Boxed: at 752 bytes, `AmmV4Pool` is nearly twice the size of
    /// `CpmmPool`/`LaunchpadPool` — boxing it keeps this enum small
    /// regardless of which variant is active (`clippy::large_enum_variant`).
    AmmV4(Box<AmmV4Pool>),
    Cpmm(CpmmPool),
    LaunchLab(LaunchpadPool),
}

/// Always returns [`DecodeError::UnsupportedVariant`] — see this module's
/// doc comment for why.
pub fn decode_clmm(_data: &[u8]) -> DecodeResult<()> {
    Err(DecodeError::UnsupportedVariant(
        "Raydium CLMM pool state is not decoded by this crate yet — its tick-array/reward-info \
         layout was not verified to the same confidence as AMM V4/CPMM/LaunchLab within this \
         task's scope; see raydium.rs's module doc comment"
            .to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amm_v4_bytes() -> Vec<u8> {
        let mut bytes = Vec::with_capacity(AmmV4Pool::LEN);
        for i in 0..32u64 {
            bytes.extend_from_slice(&(i + 1).to_le_bytes());
        }
        bytes.extend_from_slice(&1_000u128.to_le_bytes());
        bytes.extend_from_slice(&2_000u128.to_le_bytes());
        bytes.extend_from_slice(&3u64.to_le_bytes());
        bytes.extend_from_slice(&4_000u128.to_le_bytes());
        bytes.extend_from_slice(&5_000u128.to_le_bytes());
        bytes.extend_from_slice(&6u64.to_le_bytes());
        for b in 0u8..12 {
            bytes.extend_from_slice(&[b; 32]);
        }
        bytes.extend_from_slice(&999u64.to_le_bytes()); // lpReserve
        bytes.extend_from_slice(&[0u8; 24]); // trailing padding
        assert_eq!(bytes.len(), AmmV4Pool::LEN);
        bytes
    }

    #[test]
    fn decodes_a_full_amm_v4_pool_at_its_exact_known_length() {
        let pool = AmmV4Pool::decode(&amm_v4_bytes()).expect("decodes");
        assert_eq!(pool.config.status, 1);
        assert_eq!(pool.config.orderbook_to_init_time, 32);
        assert_eq!(pool.swap_base_in_amount, 1_000);
        assert_eq!(pool.swap_quote_to_base_fee, 6);
        assert_eq!(pool.base_vault.to_bytes(), [0u8; 32]);
        assert_eq!(pool.owner.to_bytes(), [11u8; 32]);
        assert_eq!(pool.lp_reserve, 999);
    }

    #[test]
    fn a_truncated_amm_v4_pool_is_a_typed_error() {
        let bytes = &amm_v4_bytes()[..100];
        assert!(AmmV4Pool::decode(bytes).is_err());
    }

    fn cpmm_bytes() -> Vec<u8> {
        let mut bytes = vec![0u8; 8]; // discriminator, unchecked
        for b in 0u8..10 {
            bytes.extend_from_slice(&[b; 32]);
        }
        bytes.push(1); // bump
        bytes.push(2); // status
        bytes.push(6); // lp_decimals
        bytes.push(9); // mint_decimal_a
        bytes.push(6); // mint_decimal_b
        bytes.extend_from_slice(&100u64.to_le_bytes()); // lp_amount
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        bytes.extend_from_slice(&3u64.to_le_bytes());
        bytes.extend_from_slice(&4u64.to_le_bytes());
        bytes.extend_from_slice(&1_700_000_000u64.to_le_bytes()); // open_time
        bytes.extend_from_slice(&555u64.to_le_bytes()); // epoch
        bytes
    }

    #[test]
    fn decodes_a_cpmm_pool_skipping_the_unchecked_discriminator() {
        let pool = CpmmPool::decode(&cpmm_bytes()).expect("decodes");
        assert_eq!(pool.config_id.to_bytes(), [0u8; 32]);
        assert_eq!(pool.observation_id.to_bytes(), [9u8; 32]);
        assert_eq!(pool.bump, 1);
        assert_eq!(pool.lp_amount, 100);
        assert_eq!(pool.epoch, 555);
    }

    fn launchpad_bytes() -> Vec<u8> {
        let mut bytes = vec![0u8; 8]; // discriminator, unchecked
        bytes.extend_from_slice(&42u64.to_le_bytes()); // epoch
        bytes.push(1); // bump
        bytes.push(2); // status
        bytes.push(6); // mint_decimals_a
        bytes.push(9); // mint_decimals_b
        bytes.push(0); // migrate_type
        for v in 1u64..=10 {
            bytes.extend_from_slice(&(v * 100).to_le_bytes());
        }
        for v in 1u64..=5 {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for b in 0u8..7 {
            bytes.extend_from_slice(&[b; 32]);
        }
        bytes
    }

    #[test]
    fn decodes_a_launchpad_pool_including_its_embedded_vesting_schedule() {
        let pool = LaunchpadPool::decode(&launchpad_bytes()).expect("decodes");
        assert_eq!(pool.epoch, 42);
        assert_eq!(pool.supply, 100);
        assert_eq!(pool.vesting_schedule.total_locked_amount, 1);
        assert_eq!(pool.vesting_schedule.total_allocated_share, 5);
        assert_eq!(pool.creator.to_bytes(), [6u8; 32]);
    }

    #[test]
    fn clmm_is_a_typed_unsupported_variant_not_a_panic() {
        match decode_clmm(&[0u8; 16]) {
            Err(DecodeError::UnsupportedVariant(_)) => {}
            other => panic!("expected UnsupportedVariant, got {other:?}"),
        }
    }

    #[test]
    fn raydium_pool_enum_wraps_each_decoded_variant() {
        let a = RaydiumPool::AmmV4(Box::new(AmmV4Pool::decode(&amm_v4_bytes()).unwrap()));
        let c = RaydiumPool::Cpmm(CpmmPool::decode(&cpmm_bytes()).unwrap());
        let l = RaydiumPool::LaunchLab(LaunchpadPool::decode(&launchpad_bytes()).unwrap());
        assert!(matches!(a, RaydiumPool::AmmV4(_)));
        assert!(matches!(c, RaydiumPool::Cpmm(_)));
        assert!(matches!(l, RaydiumPool::LaunchLab(_)));
    }
}
