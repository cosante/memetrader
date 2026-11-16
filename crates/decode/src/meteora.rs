//! Meteora DLMM/DBC/DAMM pool decode.
//!
//! DLMM's `LbPair` and DBC's `VirtualPool`/`PoolState` are `bytemuck`
//! zero-copy accounts with `#[repr(C)]` layout — every gap between the
//! fields this module reads is a real, computed alignment gap, not a
//! guess: this crate's own byte-offset calculator (a short Python script,
//! not checked in) walked each real IDL's field list applying C struct
//! alignment rules and the resulting per-field offsets were cross-checked
//! against this crate's own total-size expectation (`LbPair` = 896 bytes,
//! DBC `PoolState` = 416 bytes) before a single `skip`/read call below was
//! written. DAMM's `Pool` has no `serialization`/`repr` marker in its IDL
//! — it is standard sequential Borsh, so no alignment gaps exist there at
//! all; every `skip` in [`DammPool::decode`] skips a real, explicitly
//! named padding *field*, not an inferred gap.
//!
//! Sources (all fetched 2026-11-17): npm `@meteora-ag/dlmm` 1.9.14
//! (`idl_default` embedded in `dist/index.js`), npm
//! `@meteora-ag/dynamic-bonding-curve-sdk` 2.0.0 (same embedding pattern),
//! npm `@meteora-ag/dynamic-amm-sdk` 2.0.0 (`dist/cjs/src/amm/idl.json`).
//!
//! `testdata/meteora_lb.bin` decodes as [`LbPair`] — DLMM's own UI/docs
//! call a DLMM pool an "LB Pair" ("Liquidity Book Pair"), which is the
//! file-tree's own naming for this fixture; it is not a `BinArray` (the
//! separate, per-price-range account DLMM uses to store individual bins'
//! liquidity, which this crate does not decode — [`MeteoraPool`] has no
//! bin-array variant, matching the file-tree's own `MeteoraPool` key
//! type).

use solana_sdk::pubkey::Pubkey;

use crate::error::DecodeResult;
use crate::ByteCursor;

/// `sha256(b"account:LbPair")[..8]`.
pub const LB_PAIR_DISCRIMINATOR: [u8; 8] = [33, 11, 49, 98, 181, 101, 177, 13];
/// `sha256(b"account:VirtualPool")[..8]`.
pub const VIRTUAL_POOL_DISCRIMINATOR: [u8; 8] = [213, 224, 5, 209, 98, 69, 119, 92];
/// `sha256(b"account:Pool")[..8]` — shared verbatim with PumpSwap's own
/// `Pool` account (see `pumpswap.rs`): the Anchor discriminator only
/// needs to be unique *within* one program's own accounts, and dispatch
/// here is keyed by owning program id first, so the collision is
/// harmless.
pub const DAMM_POOL_DISCRIMINATOR: [u8; 8] = crate::pumpswap::POOL_DISCRIMINATOR;

/// DLMM's `LbPair`, partially decoded — every field below has a verified
/// byte offset (see module doc comment); `StaticParameters`/
/// `VariableParameters`/`reward_infos`/the bin-array bitmap/padding are
/// real but not surfaced as named fields yet, since nothing downstream of
/// this crate needs them for a first trading decision (identity, active
/// price bin, and the two reserve vault addresses are what matters).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LbPair {
    pub pair_type: u8,
    pub active_id: i32,
    pub bin_step: u16,
    pub status: u8,
    pub token_x_mint: Pubkey,
    pub token_y_mint: Pubkey,
    pub reserve_x: Pubkey,
    pub reserve_y: Pubkey,
    pub protocol_fee_amount_x: u64,
    pub protocol_fee_amount_y: u64,
    pub oracle: Pubkey,
    pub last_updated_at: i64,
    pub activation_point: u64,
    pub pre_activation_duration: u64,
    pub creator: Pubkey,
    pub version: u8,
}

impl LbPair {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Meteora LbPair");
        let disc = cursor.discriminator()?;
        if disc != LB_PAIR_DISCRIMINATOR {
            return Err(crate::error::DecodeError::DiscriminatorMismatch {
                what: "Meteora LbPair",
                got: disc,
            });
        }
        cursor.skip(32)?; // `parameters` (StaticParameters, opaque)
        cursor.skip(32)?; // `v_parameters` (VariableParameters, opaque)
        cursor.skip(1)?; // `bump_seed`
        cursor.skip(2)?; // `bin_step_seed`
        let pair_type = cursor.u8()?;
        let active_id = cursor.i32()?;
        let bin_step = cursor.u16()?;
        let status = cursor.u8()?;
        cursor.skip(1)?; // `require_base_factor_seed`
        cursor.skip(2)?; // `base_factor_seed`
        cursor.skip(1)?; // `activation_type`
        cursor.skip(1)?; // `creator_pool_on_off_control`
        let token_x_mint = cursor.pubkey("token_x_mint")?;
        let token_y_mint = cursor.pubkey("token_y_mint")?;
        let reserve_x = cursor.pubkey("reserve_x")?;
        let reserve_y = cursor.pubkey("reserve_y")?;
        let protocol_fee_amount_x = cursor.u64()?;
        let protocol_fee_amount_y = cursor.u64()?;
        cursor.skip(32)?; // `_padding_1`
        cursor.skip(288)?; // `reward_infos` ([RewardInfo; 2])
        let oracle = cursor.pubkey("oracle")?;
        cursor.skip(128)?; // `bin_array_bitmap`
        let last_updated_at = cursor.i64()?;
        cursor.skip(32)?; // `_padding_2`
        cursor.skip(32)?; // `pre_activation_swap_address`
        cursor.skip(32)?; // `base_key`
        let activation_point = cursor.u64()?;
        let pre_activation_duration = cursor.u64()?;
        cursor.skip(8)?; // `_padding_3`
        cursor.skip(8)?; // `_padding_4`
        let creator = cursor.pubkey("creator")?;
        cursor.skip(1)?; // `token_mint_x_program_flag`
        cursor.skip(1)?; // `token_mint_y_program_flag`
        let version = cursor.u8()?;
        Ok(Self {
            pair_type,
            active_id,
            bin_step,
            status,
            token_x_mint,
            token_y_mint,
            reserve_x,
            reserve_y,
            protocol_fee_amount_x,
            protocol_fee_amount_y,
            oracle,
            last_updated_at,
            activation_point,
            pre_activation_duration,
            creator,
            version,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolatilityTracker {
    pub last_update_timestamp: u64,
    pub sqrt_price_reference: u128,
    pub volatility_accumulator: u128,
    pub volatility_reference: u128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolMetrics {
    pub total_protocol_base_fee: u64,
    pub total_protocol_quote_fee: u64,
    pub total_trading_base_fee: u64,
    pub total_trading_quote_fee: u64,
}

/// Meteora DBC's `VirtualPool` account (its `PoolState` inner type,
/// decoded flat — the IDL's `VirtualPool` wrapper has no fields of its
/// own beyond `pool_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualPool {
    pub volatility_tracker: VolatilityTracker,
    pub config: Pubkey,
    pub creator: Pubkey,
    pub base_mint: Pubkey,
    pub base_vault: Pubkey,
    pub quote_vault: Pubkey,
    pub base_reserve: u64,
    pub quote_reserve: u64,
    pub protocol_base_fee: u64,
    pub protocol_quote_fee: u64,
    pub partner_base_fee: u64,
    pub partner_quote_fee: u64,
    pub sqrt_price: u128,
    pub activation_point: u64,
    pub pool_type: u8,
    pub is_migrated: u8,
    pub migration_progress: u8,
    pub metrics: PoolMetrics,
    pub finish_curve_timestamp: u64,
    pub creator_base_fee: u64,
    pub creator_quote_fee: u64,
    pub has_swap: u8,
    pub protocol_liquidity_migration_fee_bps: u16,
    pub protocol_migration_base_fee_amount: u64,
    pub protocol_migration_quote_fee_amount: u64,
}

impl VirtualPool {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Meteora VirtualPool");
        let disc = cursor.discriminator()?;
        if disc != VIRTUAL_POOL_DISCRIMINATOR {
            return Err(crate::error::DecodeError::DiscriminatorMismatch {
                what: "Meteora VirtualPool",
                got: disc,
            });
        }
        let volatility_tracker = VolatilityTracker {
            last_update_timestamp: cursor.u64()?,
            sqrt_price_reference: {
                cursor.skip(8)?; // `padding`
                cursor.u128()?
            },
            volatility_accumulator: cursor.u128()?,
            volatility_reference: cursor.u128()?,
        };
        let config = cursor.pubkey("config")?;
        let creator = cursor.pubkey("creator")?;
        let base_mint = cursor.pubkey("base_mint")?;
        let base_vault = cursor.pubkey("base_vault")?;
        let quote_vault = cursor.pubkey("quote_vault")?;
        let base_reserve = cursor.u64()?;
        let quote_reserve = cursor.u64()?;
        let protocol_base_fee = cursor.u64()?;
        let protocol_quote_fee = cursor.u64()?;
        let partner_base_fee = cursor.u64()?;
        let partner_quote_fee = cursor.u64()?;
        let sqrt_price = cursor.u128()?;
        let activation_point = cursor.u64()?;
        let pool_type = cursor.u8()?;
        let is_migrated = cursor.u8()?;
        cursor.skip(1)?; // `is_partner_withdraw_surplus`
        cursor.skip(1)?; // `is_protocol_withdraw_surplus`
        let migration_progress = cursor.u8()?;
        cursor.skip(1)?; // `is_withdraw_leftover`
        cursor.skip(1)?; // `is_creator_withdraw_surplus`
        cursor.skip(1)?; // `migration_fee_withdraw_status`
        let metrics = PoolMetrics {
            total_protocol_base_fee: cursor.u64()?,
            total_protocol_quote_fee: cursor.u64()?,
            total_trading_base_fee: cursor.u64()?,
            total_trading_quote_fee: cursor.u64()?,
        };
        let finish_curve_timestamp = cursor.u64()?;
        let creator_base_fee = cursor.u64()?;
        let creator_quote_fee = cursor.u64()?;
        cursor.skip(1)?; // `legacy_creation_fee_bits`
        cursor.skip(1)?; // `creation_fee_bits`
        let has_swap = cursor.u8()?;
        cursor.skip(5)?; // `_padding_0`
        let protocol_liquidity_migration_fee_bps = cursor.u16()?;
        cursor.skip(6)?; // `_padding_1`
        let protocol_migration_base_fee_amount = cursor.u64()?;
        let protocol_migration_quote_fee_amount = cursor.u64()?;
        Ok(Self {
            volatility_tracker,
            config,
            creator,
            base_mint,
            base_vault,
            quote_vault,
            base_reserve,
            quote_reserve,
            protocol_base_fee,
            protocol_quote_fee,
            partner_base_fee,
            partner_quote_fee,
            sqrt_price,
            activation_point,
            pool_type,
            is_migrated,
            migration_progress,
            metrics,
            finish_curve_timestamp,
            creator_base_fee,
            creator_quote_fee,
            has_swap,
            protocol_liquidity_migration_fee_bps,
            protocol_migration_base_fee_amount,
            protocol_migration_quote_fee_amount,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolFees {
    pub trade_fee_numerator: u64,
    pub trade_fee_denominator: u64,
    pub protocol_trade_fee_numerator: u64,
    pub protocol_trade_fee_denominator: u64,
}

/// `PoolType`/`CurveType`'s Borsh enum tag — both are plain, data-less
/// Rust enums, so Borsh encodes the variant index as a single `u8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DammPoolType {
    Permissioned,
    Permissionless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DammCurveType {
    ConstantProduct,
    Stable,
}

/// Meteora DAMM's (legacy "Dynamic AMM") `Pool` account — standard
/// sequential Borsh, no alignment gaps (see module doc comment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DammPool {
    pub lp_mint: Pubkey,
    pub token_a_mint: Pubkey,
    pub token_b_mint: Pubkey,
    pub a_vault: Pubkey,
    pub b_vault: Pubkey,
    pub a_vault_lp: Pubkey,
    pub b_vault_lp: Pubkey,
    pub a_vault_lp_bump: u8,
    pub enabled: bool,
    pub protocol_token_a_fee: Pubkey,
    pub protocol_token_b_fee: Pubkey,
    pub fee_last_updated_at: u64,
    pub fees: PoolFees,
    pub pool_type: DammPoolType,
    pub stake: Pubkey,
    pub total_locked_lp: u64,
    pub lp_mint_supply: u64,
    pub curve_type: DammCurveType,
}

impl DammPool {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "Meteora DammPool");
        let disc = cursor.discriminator()?;
        if disc != DAMM_POOL_DISCRIMINATOR {
            return Err(crate::error::DecodeError::DiscriminatorMismatch {
                what: "Meteora DammPool",
                got: disc,
            });
        }
        let lp_mint = cursor.pubkey("lp_mint")?;
        let token_a_mint = cursor.pubkey("token_a_mint")?;
        let token_b_mint = cursor.pubkey("token_b_mint")?;
        let a_vault = cursor.pubkey("a_vault")?;
        let b_vault = cursor.pubkey("b_vault")?;
        let a_vault_lp = cursor.pubkey("a_vault_lp")?;
        let b_vault_lp = cursor.pubkey("b_vault_lp")?;
        let a_vault_lp_bump = cursor.u8()?;
        let enabled = cursor.bool()?;
        let protocol_token_a_fee = cursor.pubkey("protocol_token_a_fee")?;
        let protocol_token_b_fee = cursor.pubkey("protocol_token_b_fee")?;
        let fee_last_updated_at = cursor.u64()?;
        cursor.skip(24)?; // `_padding0`
        let fees = PoolFees {
            trade_fee_numerator: cursor.u64()?,
            trade_fee_denominator: cursor.u64()?,
            protocol_trade_fee_numerator: cursor.u64()?,
            protocol_trade_fee_denominator: cursor.u64()?,
        };
        let pool_type = match cursor.u8()? {
            0 => DammPoolType::Permissioned,
            1 => DammPoolType::Permissionless,
            tag => {
                return Err(crate::error::DecodeError::UnrecognizedTag {
                    field: "pool_type",
                    tag,
                })
            }
        };
        let stake = cursor.pubkey("stake")?;
        let total_locked_lp = cursor.u64()?;
        cursor.skip(73)?; // `bootstrapping` (Bootstrapping, opaque)
        cursor.skip(56)?; // `partner_info` (PartnerInfo, opaque)
        let lp_mint_supply = cursor.u64()?;
        cursor.skip(334)?; // `padding` (Padding, opaque)
        let curve_type = match cursor.u8()? {
            0 => DammCurveType::ConstantProduct,
            1 => DammCurveType::Stable,
            tag => {
                return Err(crate::error::DecodeError::UnrecognizedTag {
                    field: "curve_type",
                    tag,
                })
            }
        };
        Ok(Self {
            lp_mint,
            token_a_mint,
            token_b_mint,
            a_vault,
            b_vault,
            a_vault_lp,
            b_vault_lp,
            a_vault_lp_bump,
            enabled,
            protocol_token_a_fee,
            protocol_token_b_fee,
            fee_last_updated_at,
            fees,
            pool_type,
            stake,
            total_locked_lp,
            lp_mint_supply,
            curve_type,
        })
    }
}

/// Any decoded Meteora pool, tagged by which program it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeteoraPool {
    Dlmm(LbPair),
    DynamicBondingCurve(VirtualPool),
    DynamicAmm(DammPool),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lb_pair_bytes() -> Vec<u8> {
        let mut b = LB_PAIR_DISCRIMINATOR.to_vec();
        b.extend_from_slice(&[0u8; 32]); // parameters
        b.extend_from_slice(&[0u8; 32]); // v_parameters
        b.push(1); // bump_seed
        b.extend_from_slice(&[0u8; 2]); // bin_step_seed
        b.push(0); // pair_type
        b.extend_from_slice(&(-5i32).to_le_bytes()); // active_id
        b.extend_from_slice(&25u16.to_le_bytes()); // bin_step
        b.push(1); // status
        b.push(0); // require_base_factor_seed
        b.extend_from_slice(&[0u8; 2]); // base_factor_seed
        b.push(0); // activation_type
        b.push(0); // creator_pool_on_off_control
        b.extend_from_slice(&[1u8; 32]); // token_x_mint
        b.extend_from_slice(&[2u8; 32]); // token_y_mint
        b.extend_from_slice(&[3u8; 32]); // reserve_x
        b.extend_from_slice(&[4u8; 32]); // reserve_y
        b.extend_from_slice(&10u64.to_le_bytes()); // protocol_fee.amount_x
        b.extend_from_slice(&20u64.to_le_bytes()); // protocol_fee.amount_y
        b.extend_from_slice(&[0u8; 32]); // _padding_1
        b.extend_from_slice(&[0u8; 288]); // reward_infos
        b.extend_from_slice(&[5u8; 32]); // oracle
        b.extend_from_slice(&[0u8; 128]); // bin_array_bitmap
        b.extend_from_slice(&1_700_000_000i64.to_le_bytes()); // last_updated_at
        b.extend_from_slice(&[0u8; 32]); // _padding_2
        b.extend_from_slice(&[0u8; 32]); // pre_activation_swap_address
        b.extend_from_slice(&[0u8; 32]); // base_key
        b.extend_from_slice(&999u64.to_le_bytes()); // activation_point
        b.extend_from_slice(&3u64.to_le_bytes()); // pre_activation_duration
        b.extend_from_slice(&[0u8; 8]); // _padding_3
        b.extend_from_slice(&[0u8; 8]); // _padding_4
        b.extend_from_slice(&[6u8; 32]); // creator
        b.push(0); // token_mint_x_program_flag
        b.push(0); // token_mint_y_program_flag
        b.push(2); // version
        b.extend_from_slice(&[0u8; 21]); // _reserved
        assert_eq!(b.len(), 8 + 896);
        b
    }

    #[test]
    fn decodes_an_lb_pair_at_every_computed_offset() {
        let pair = LbPair::decode(&lb_pair_bytes()).expect("decodes");
        assert_eq!(pair.active_id, -5);
        assert_eq!(pair.bin_step, 25);
        assert_eq!(pair.status, 1);
        assert_eq!(pair.token_x_mint.to_bytes(), [1u8; 32]);
        assert_eq!(pair.reserve_y.to_bytes(), [4u8; 32]);
        assert_eq!(pair.protocol_fee_amount_x, 10);
        assert_eq!(pair.oracle.to_bytes(), [5u8; 32]);
        assert_eq!(pair.last_updated_at, 1_700_000_000);
        assert_eq!(pair.activation_point, 999);
        assert_eq!(pair.creator.to_bytes(), [6u8; 32]);
        assert_eq!(pair.version, 2);
    }

    fn virtual_pool_bytes() -> Vec<u8> {
        let mut b = VIRTUAL_POOL_DISCRIMINATOR.to_vec();
        b.extend_from_slice(&111u64.to_le_bytes()); // last_update_timestamp
        b.extend_from_slice(&[0u8; 8]); // padding
        b.extend_from_slice(&1u128.to_le_bytes()); // sqrt_price_reference
        b.extend_from_slice(&2u128.to_le_bytes()); // volatility_accumulator
        b.extend_from_slice(&3u128.to_le_bytes()); // volatility_reference
        b.extend_from_slice(&[1u8; 32]); // config
        b.extend_from_slice(&[2u8; 32]); // creator
        b.extend_from_slice(&[3u8; 32]); // base_mint
        b.extend_from_slice(&[4u8; 32]); // base_vault
        b.extend_from_slice(&[5u8; 32]); // quote_vault
        b.extend_from_slice(&10u64.to_le_bytes()); // base_reserve
        b.extend_from_slice(&20u64.to_le_bytes()); // quote_reserve
        b.extend_from_slice(&1u64.to_le_bytes()); // protocol_base_fee
        b.extend_from_slice(&2u64.to_le_bytes()); // protocol_quote_fee
        b.extend_from_slice(&3u64.to_le_bytes()); // partner_base_fee
        b.extend_from_slice(&4u64.to_le_bytes()); // partner_quote_fee
        b.extend_from_slice(&999u128.to_le_bytes()); // sqrt_price
        b.extend_from_slice(&42u64.to_le_bytes()); // activation_point
        b.push(1); // pool_type
        b.push(0); // is_migrated
        b.push(0); // is_partner_withdraw_surplus
        b.push(0); // is_protocol_withdraw_surplus
        b.push(5); // migration_progress
        b.push(0); // is_withdraw_leftover
        b.push(0); // is_creator_withdraw_surplus
        b.push(0); // migration_fee_withdraw_status
        b.extend_from_slice(&1u64.to_le_bytes());
        b.extend_from_slice(&2u64.to_le_bytes());
        b.extend_from_slice(&3u64.to_le_bytes());
        b.extend_from_slice(&4u64.to_le_bytes());
        b.extend_from_slice(&777u64.to_le_bytes()); // finish_curve_timestamp
        b.extend_from_slice(&1u64.to_le_bytes()); // creator_base_fee
        b.extend_from_slice(&2u64.to_le_bytes()); // creator_quote_fee
        b.push(0); // legacy_creation_fee_bits
        b.push(0); // creation_fee_bits
        b.push(1); // has_swap
        b.extend_from_slice(&[0u8; 5]); // _padding_0
        b.extend_from_slice(&250u16.to_le_bytes()); // protocol_liquidity_migration_fee_bps
        b.extend_from_slice(&[0u8; 6]); // _padding_1
        b.extend_from_slice(&5u64.to_le_bytes()); // protocol_migration_base_fee_amount
        b.extend_from_slice(&6u64.to_le_bytes()); // protocol_migration_quote_fee_amount
        assert_eq!(b.len(), 8 + 416 - 24); // trailing `_padding_2` (3x u64) not written
        b
    }

    #[test]
    fn decodes_a_dbc_virtual_pool_at_every_computed_offset() {
        let pool = VirtualPool::decode(&virtual_pool_bytes()).expect("decodes");
        assert_eq!(pool.volatility_tracker.last_update_timestamp, 111);
        assert_eq!(pool.volatility_tracker.sqrt_price_reference, 1);
        assert_eq!(pool.base_mint.to_bytes(), [3u8; 32]);
        assert_eq!(pool.base_reserve, 10);
        assert_eq!(pool.sqrt_price, 999);
        assert_eq!(pool.pool_type, 1);
        assert_eq!(pool.migration_progress, 5);
        assert_eq!(pool.metrics.total_protocol_base_fee, 1);
        assert_eq!(pool.has_swap, 1);
        assert_eq!(pool.protocol_liquidity_migration_fee_bps, 250);
        assert_eq!(pool.protocol_migration_base_fee_amount, 5);
    }

    fn damm_pool_bytes() -> Vec<u8> {
        let mut b = DAMM_POOL_DISCRIMINATOR.to_vec();
        for i in 0u8..7 {
            b.extend_from_slice(&[i + 1; 32]);
        }
        b.push(9); // a_vault_lp_bump
        b.push(1); // enabled
        b.extend_from_slice(&[8u8; 32]); // protocol_token_a_fee
        b.extend_from_slice(&[9u8; 32]); // protocol_token_b_fee
        b.extend_from_slice(&555u64.to_le_bytes()); // fee_last_updated_at
        b.extend_from_slice(&[0u8; 24]); // _padding0
        b.extend_from_slice(&1u64.to_le_bytes());
        b.extend_from_slice(&2u64.to_le_bytes());
        b.extend_from_slice(&3u64.to_le_bytes());
        b.extend_from_slice(&4u64.to_le_bytes());
        b.push(1); // pool_type = Permissionless
        b.extend_from_slice(&[10u8; 32]); // stake
        b.extend_from_slice(&777u64.to_le_bytes()); // total_locked_lp
        b.extend_from_slice(&[0u8; 73]); // bootstrapping
        b.extend_from_slice(&[0u8; 56]); // partner_info
        b.extend_from_slice(&888u64.to_le_bytes()); // lp_mint_supply
        b.extend_from_slice(&[0u8; 334]); // padding
        b.push(0); // curve_type = ConstantProduct
        assert_eq!(b.len(), 8 + 867);
        b
    }

    #[test]
    fn decodes_a_damm_pool_with_no_alignment_gaps() {
        let pool = DammPool::decode(&damm_pool_bytes()).expect("decodes");
        assert_eq!(pool.lp_mint.to_bytes(), [1u8; 32]);
        assert_eq!(pool.token_b_mint.to_bytes(), [3u8; 32]);
        assert_eq!(pool.a_vault_lp_bump, 9);
        assert!(pool.enabled);
        assert_eq!(pool.fee_last_updated_at, 555);
        assert_eq!(pool.fees.trade_fee_numerator, 1);
        assert_eq!(pool.pool_type, DammPoolType::Permissionless);
        assert_eq!(pool.total_locked_lp, 777);
        assert_eq!(pool.lp_mint_supply, 888);
        assert_eq!(pool.curve_type, DammCurveType::ConstantProduct);
    }

    #[test]
    fn an_unrecognized_pool_type_tag_is_a_typed_error_not_a_panic() {
        let mut bytes = damm_pool_bytes();
        let pool_type_offset = 8 + 32 * 7 + 1 + 1 + 32 * 2 + 8 + 24 + 32;
        bytes[pool_type_offset] = 9;
        match DammPool::decode(&bytes) {
            Err(crate::error::DecodeError::UnrecognizedTag {
                field: "pool_type",
                tag: 9,
            }) => {}
            other => panic!("expected UnrecognizedTag, got {other:?}"),
        }
    }

    #[test]
    fn meteora_pool_enum_wraps_each_decoded_variant() {
        let d = MeteoraPool::Dlmm(LbPair::decode(&lb_pair_bytes()).unwrap());
        let v =
            MeteoraPool::DynamicBondingCurve(VirtualPool::decode(&virtual_pool_bytes()).unwrap());
        let a = MeteoraPool::DynamicAmm(DammPool::decode(&damm_pool_bytes()).unwrap());
        assert!(matches!(d, MeteoraPool::Dlmm(_)));
        assert!(matches!(v, MeteoraPool::DynamicBondingCurve(_)));
        assert!(matches!(a, MeteoraPool::DynamicAmm(_)));
    }
}
