//! Parabolic's Meteora DBC partner config: the curve and fee rules every
//! verified launch trades on. Built by `create_config` (permissionless; the
//! config is a fresh keypair, `fee_claimer` receives the partner fee, so at
//! mainnet that is Superteam's wallet). Hand-encoded `ConfigParameters`
//! (Borsh, field order as in Meteora's `process_create_config.rs`).
//!
//! The defaults are chosen for a fair launch:
//! - dynamic supply: the program mints `swap * 1.25 + migration` and burns
//!   what is unsold at graduation, so there are no leftover tokens for
//!   anyone; ~1B tokens end up in circulation,
//! - one curve segment, 80% of supply sold on the curve, 20% seeds the
//!   DAMM v2 pool at the graduation price (price continuity),
//! - anti-sniper fee: 50% at open, -0.5 pt every 3 s, 1% after ~5 min;
//!   the dev's buy inside the create transaction pays the 1% minimum,
//! - every fee in SOL, creator share > 0 (what dev-pool vests),
//! - graduation LP permanently locked (fees claimable, liquidity not),
//! - immutable metadata.

use solana_sdk::instruction::{AccountMeta, Instruction};

/// Parabolic's devnet DBC partner config (created by `parabolic-admin
/// create-dbc-config`, tx 4dg2qBdq3J4NHewuaZByzmhZnYqyVfmjfXb62j2iYCc8HcTysMuEEqfXJKqdjWuNoi5v4q5tnwZM9NaCrQmkSQR1).
pub const DEVNET_DBC_CONFIG: &str = "EmKbesHeeLybwp5n7x6x5QT4BLEdHriBWZaw6e6d9QH";
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::dbc::{dbc_event_authority, dbc_program_id, NATIVE_MINT};
use crate::dbc_create::{COLLECT_FEE_QUOTE, MIGRATION_DAMM_V2, TOKEN_TYPE_SPL};

pub const CREATE_CONFIG_DISCRIMINATOR: [u8; 8] = [201, 207, 243, 114, 75, 111, 47, 189];

/// Meteora's bounds (`constants.rs`).
pub const MIN_SQRT_PRICE: u128 = 4_295_048_016;
pub const MAX_SQRT_PRICE: u128 = 79_226_673_521_066_979_257_578_248_091;
pub const FEE_DENOMINATOR: u64 = 1_000_000_000;
const MIN_FEE_NUMERATOR: u64 = 2_500_000;
const MAX_FEE_NUMERATOR: u64 = 990_000_000;

const BASE_FEE_SCHEDULER_LINEAR: u8 = 0;
const ACTIVATION_TIMESTAMP: u8 = 1;
const MIGRATION_FEE_FIXED_25_BPS: u8 = 0;
const TOKEN_AUTHORITY_IMMUTABLE: u8 = 1;

/// What a partner picks; `derive` turns it into the on-chain parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchCurve {
    /// SOL (lamports) raised on the curve before graduation.
    pub migration_quote_lamports: u64,
    /// Whole tokens in circulation after graduation.
    pub total_tokens: u64,
    pub decimals: u8,
    /// Share of `total_tokens` sold on the curve, in percent (rest seeds
    /// the graduated pool). Sets the price multiple: m/a = pct/(100-pct).
    pub curve_supply_pct: u8,
    /// Share of the partner's trading fee passed to the creator, percent.
    pub creator_fee_pct: u8,
    /// Anti-sniper fee at open, as a numerator of 1e9 (500_000_000 = 50%).
    pub open_fee_numerator: u64,
    /// Fee once the decay is over (10_000_000 = 1%).
    pub floor_fee_numerator: u64,
    /// Decay steps and their length in seconds.
    pub decay_periods: u16,
    pub decay_period_secs: u64,
}

impl Default for LaunchCurve {
    fn default() -> Self {
        Self {
            migration_quote_lamports: 80_000_000_000,
            total_tokens: 1_000_000_000,
            decimals: 6,
            curve_supply_pct: 80,
            creator_fee_pct: 50,
            open_fee_numerator: 500_000_000,
            floor_fee_numerator: 10_000_000,
            decay_periods: 98,
            decay_period_secs: 3,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CurveError {
    #[error("decimals must be 6..=9")]
    Decimals,
    #[error("curve_supply_pct must be 51..=95")]
    CurveShare,
    #[error("creator_fee_pct must be 1..=100")]
    CreatorShare,
    #[error("fees must satisfy 0.25% <= floor <= open <= 99% and decay to the floor exactly")]
    Fees,
    #[error("the migration threshold and supply give a price outside Meteora's range")]
    Price,
}

/// The derived curve: start price, the single segment and the expected
/// amounts (the program recomputes and checks them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DerivedCurve {
    pub sqrt_start_price: u128,
    pub sqrt_migration_price: u128,
    pub liquidity: u128,
}

fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = (n as f64).sqrt() as u128;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

impl LaunchCurve {
    pub fn validate(&self) -> Result<(), CurveError> {
        if !(6..=9).contains(&self.decimals) {
            return Err(CurveError::Decimals);
        }
        if !(51..=95).contains(&self.curve_supply_pct) {
            return Err(CurveError::CurveShare);
        }
        if !(1..=100).contains(&self.creator_fee_pct) {
            return Err(CurveError::CreatorShare);
        }
        let step = self.fee_step();
        let decays_exactly = self.decay_periods == 0
            || (step > 0
                && self.open_fee_numerator - step * u64::from(self.decay_periods)
                    == self.floor_fee_numerator);
        if self.floor_fee_numerator < MIN_FEE_NUMERATOR
            || self.open_fee_numerator > MAX_FEE_NUMERATOR
            || self.floor_fee_numerator > self.open_fee_numerator
            || (self.decay_periods > 0) != (self.decay_period_secs > 0)
            || !decays_exactly
        {
            return Err(CurveError::Fees);
        }
        Ok(())
    }

    fn fee_step(&self) -> u64 {
        if self.decay_periods == 0 {
            return 0;
        }
        (self
            .open_fee_numerator
            .saturating_sub(self.floor_fee_numerator))
            / u64::from(self.decay_periods)
    }

    /// Single segment from `a` (start) to `MAX_SQRT_PRICE` with liquidity
    /// `L`, graduation at `m`. With quote `Q` raised, migration base
    /// `M ~= Q * 2^128 / m^2` (DAMM v2 full range at price m) and curve
    /// base `B = Q * 2^128 / (a * m)`, so `B / M = m / a`. Setting
    /// `M = total * (100 - pct)%` fixes `m`, the share fixes `a`, and
    /// `L = Q * 2^128 / (m - a)` makes exactly `Q` buy the curve up to `m`.
    pub fn derive(&self) -> Result<DerivedCurve, CurveError> {
        self.validate()?;
        let raw_total = u128::from(self.total_tokens)
            .checked_mul(10u128.pow(u32::from(self.decimals)))
            .ok_or(CurveError::Price)?;
        let migration_base = raw_total * u128::from(100 - self.curve_supply_pct) / 100;
        let q = u128::from(self.migration_quote_lamports);
        // m = 2^64 * sqrt(Q / M), computed as sqrt(Q * 2^128 / M).
        let m_sq = (q << 64)
            .checked_div(migration_base)
            .ok_or(CurveError::Price)?;
        let m = isqrt(m_sq.checked_mul(1u128 << 64).ok_or(CurveError::Price)?);
        let a = m * u128::from(100 - self.curve_supply_pct) / u128::from(self.curve_supply_pct);
        if a < MIN_SQRT_PRICE || m >= MAX_SQRT_PRICE || a >= m {
            return Err(CurveError::Price);
        }
        // L = Q * 2^128 / (m - a) = Q * ((2^128 - 1) / (m - a)), within 1 ulp.
        let per_quote = u128::MAX / (m - a);
        let liquidity = q.checked_mul(per_quote).ok_or(CurveError::Price)?;
        Ok(DerivedCurve {
            sqrt_start_price: a,
            sqrt_migration_price: m,
            liquidity,
        })
    }

    /// Borsh `ConfigParameters`.
    pub fn encode(&self) -> Result<Vec<u8>, CurveError> {
        let d = self.derive()?;
        let mut o = Vec::with_capacity(400);
        // pool_fees.base_fee: cliff, first (periods), second (freq), third (step), mode
        o.extend(self.open_fee_numerator.to_le_bytes());
        o.extend(self.decay_periods.to_le_bytes());
        o.extend(self.decay_period_secs.to_le_bytes());
        o.extend(self.fee_step().to_le_bytes());
        o.push(BASE_FEE_SCHEDULER_LINEAR);
        o.push(0); // pool_fees.dynamic_fee: None
        o.push(COLLECT_FEE_QUOTE);
        o.push(MIGRATION_DAMM_V2);
        o.push(ACTIVATION_TIMESTAMP);
        o.push(TOKEN_TYPE_SPL);
        o.push(self.decimals);
        // partner liq, partner permanent locked, creator liq, creator permanent locked
        o.extend([0, 50, 0, 50]);
        o.extend(self.migration_quote_lamports.to_le_bytes());
        o.extend(d.sqrt_start_price.to_le_bytes());
        o.extend([0u8; 40]); // locked_vesting: none
        o.push(MIGRATION_FEE_FIXED_25_BPS);
        o.push(0); // token_supply: None (dynamic, unsold burned)
        o.push(self.creator_fee_pct);
        o.push(TOKEN_AUTHORITY_IMMUTABLE);
        o.extend([0, 0]); // migration_fee: none
        o.extend([0, 0, 0, 0]); // migrated_pool_fee: unused with a fixed option
        o.extend(0u64.to_le_bytes()); // pool_creation_fee
        o.extend([0u8; 13]); // partner_liquidity_vesting_info
        o.extend([0u8; 13]); // creator_liquidity_vesting_info
        o.push(0); // migrated_pool_base_fee_mode
        o.extend([0u8; 16]); // migrated_pool_market_cap_fee_scheduler_params
        o.push(1); // enable_first_swap_with_min_fee: the dev's create-tx buy
        o.extend(0u16.to_le_bytes()); // compounding_fee_bps
        o.extend([0, 0]); // padding
        o.extend(1u32.to_le_bytes()); // curve: one point
        o.extend(MAX_SQRT_PRICE.to_le_bytes());
        o.extend(d.liquidity.to_le_bytes());
        Ok(o)
    }
}

/// DBC `create_config`. `config` is a fresh keypair that co-signs;
/// `fee_claimer` gets the partner fee (Superteam at mainnet).
pub fn build_create_config(
    payer: &Pubkey,
    config: &Pubkey,
    fee_claimer: &Pubkey,
    curve: &LaunchCurve,
) -> Result<Instruction, CurveError> {
    let mut data = CREATE_CONFIG_DISCRIMINATOR.to_vec();
    data.extend(curve.encode()?);
    let quote: Pubkey = NATIVE_MINT.parse().expect("native mint");
    Ok(Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new(*config, true),
            AccountMeta::new_readonly(*fee_claimer, false),
            // leftover_receiver: unused with dynamic supply
            AccountMeta::new_readonly(*fee_claimer, false),
            AccountMeta::new_readonly(quote, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ],
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn discriminator() {
        let h = Sha256::digest(b"global:create_config");
        assert_eq!(CREATE_CONFIG_DISCRIMINATOR, h[..8]);
    }

    #[test]
    fn default_curve_prices() {
        let d = LaunchCurve::default().derive().unwrap();
        // start price in lamports per raw unit = (a / 2^64)^2
        let p = |s: u128| (s as f64 / 2f64.powi(64)).powi(2);
        let start_mcap_sol = p(d.sqrt_start_price) * 1e15 / 1e9;
        let grad_mcap_sol = p(d.sqrt_migration_price) * 1e15 / 1e9;
        assert!((start_mcap_sol - 25.0).abs() < 0.1, "{start_mcap_sol}");
        assert!((grad_mcap_sol - 400.0).abs() < 1.0, "{grad_mcap_sol}");
        // quote to buy the curve from a to m is the threshold, within rounding
        let q = d.liquidity as f64 * (d.sqrt_migration_price - d.sqrt_start_price) as f64
            / 2f64.powi(128);
        assert!((q - 80e9).abs() / 80e9 < 1e-9, "{q}");
    }

    #[test]
    fn encoding_has_the_expected_length() {
        // fees 27+1, 5 u8, 4 pct, u64, u128, 40, 4 u8, 2, 4, u64, 13, 13, 1, 16, 1, u16, 2, vec(1 x 32)
        let len = 28 + 5 + 4 + 8 + 16 + 40 + 4 + 2 + 4 + 8 + 13 + 13 + 1 + 16 + 1 + 2 + 2 + 4 + 32;
        assert_eq!(LaunchCurve::default().encode().unwrap().len(), len);
    }

    #[test]
    fn bad_fee_decay_is_refused() {
        let c = LaunchCurve {
            floor_fee_numerator: 11_000_000,
            ..LaunchCurve::default()
        };
        assert_eq!(c.validate(), Err(CurveError::Fees));
        let c = LaunchCurve {
            floor_fee_numerator: 1_000_000,
            ..LaunchCurve::default()
        };
        assert_eq!(c.validate(), Err(CurveError::Fees));
    }
}
