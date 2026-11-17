//! LP lock/burn/unlock heuristics from official pool state — never a
//! guess at a specific third-party locker program's own account layout.
//! Every field this module reads is one `decode`'s own venue modules
//! already surface from the real on-chain pool account.
//!
//! Two different kinds of evidence exist across venues, and this module
//! is honest about which one it got:
//!
//! - Meteora DAMM's `DammPool` reports `total_locked_lp` directly — this
//!   is the most literal signal this crate can use, so [`LpView`] prefers
//!   it when present.
//! - PumpSwap's `lp_supply`, Raydium AmmV4's `lp_reserve`, and Raydium
//!   Cpmm's `lp_amount` are each documented by their own venue (see
//!   `decode::pumpswap`/`decode::raydium`) as "true circulating supply,
//!   excluding burns/lock-ups" (PumpSwap/AmmV4) or simply the pool's own
//!   recorded LP amount (Cpmm, weaker evidence, noted on
//!   [`LpView::from_raydium_cpmm`]). Comparing that circulating figure
//!   against the LP mint's own *total minted* supply (from
//!   `decode::token::MintSummary`) gives the same "how much looks
//!   burned/locked" proxy either way.
//!
//! Raydium LaunchLab and Meteora DBC are pre-migration bonding curves
//! with no LP token at all yet — there is nothing for this module to
//! read for them, by design, not by omission.

use decode::MintSummary;
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::RiskFlag;

/// Below this basis-points threshold of the LP mint's total supply
/// looking burned/locked, [`LpView::flags`] raises
/// [`RiskFlag::LpMostlyUnlocked`] — most of the liquidity could be pulled
/// by whoever still holds it.
const MOSTLY_UNLOCKED_BELOW_BPS: u16 = 5_000;

/// A venue-agnostic view of one pool's LP state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LpView {
    pub lp_mint: Pubkey,
    /// The pool's own directly-reported "locked" amount, when the venue
    /// exposes one (today, only Meteora DAMM's `total_locked_lp`).
    pub pool_reported_locked_lp: Option<u64>,
    /// The pool's own reported circulating/outstanding LP amount — see
    /// this module's doc comment for how literally "excluding lock-ups"
    /// each venue's field actually is.
    pub pool_reported_circulating_lp: u64,
}

impl LpView {
    pub fn from_pumpswap(pool: &decode::PumpSwapPool) -> Self {
        Self {
            lp_mint: pool.lp_mint,
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: pool.lp_supply,
        }
    }

    pub fn from_raydium_amm_v4(pool: &decode::AmmV4Pool) -> Self {
        Self {
            lp_mint: pool.lp_mint,
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: pool.lp_reserve,
        }
    }

    /// Weaker evidence than the other venues: Raydium Cpmm's `lp_amount`
    /// has no "excluding lock-ups" doc comment on the field itself (see
    /// `decode::raydium::CpmmPool`) — this crate still compares it against
    /// the LP mint's total supply as the same kind of proxy, just with a
    /// lower-confidence basis.
    pub fn from_raydium_cpmm(pool: &decode::CpmmPool) -> Self {
        Self {
            lp_mint: pool.mint_lp,
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: pool.lp_amount,
        }
    }

    pub fn from_meteora_damm(pool: &decode::DammPool) -> Self {
        Self {
            lp_mint: pool.lp_mint,
            pool_reported_locked_lp: Some(pool.total_locked_lp),
            pool_reported_circulating_lp: pool.lp_mint_supply,
        }
    }

    /// Extracts an [`LpView`] from whatever [`decode::DecodedAccount`] the
    /// caller already decoded, when that variant carries an LP mint this
    /// crate knows how to read. `None` for Raydium LaunchLab/CLMM and
    /// Meteora Dlmm/DynamicBondingCurve — not a gap, just no LP token to
    /// read for those (see module doc comment).
    pub fn from_decoded(account: &decode::DecodedAccount) -> Option<Self> {
        match account {
            decode::DecodedAccount::PumpSwapPool(pool) => Some(Self::from_pumpswap(pool)),
            decode::DecodedAccount::Raydium(decode::RaydiumPool::AmmV4(pool)) => {
                Some(Self::from_raydium_amm_v4(pool))
            }
            decode::DecodedAccount::Raydium(decode::RaydiumPool::Cpmm(pool)) => {
                Some(Self::from_raydium_cpmm(pool))
            }
            decode::DecodedAccount::Meteora(decode::MeteoraPool::DynamicAmm(pool)) => {
                Some(Self::from_meteora_damm(pool))
            }
            _ => None,
        }
    }

    /// How much of the LP mint's total minted supply looks burned/locked,
    /// in basis points. `None` when the LP mint's total minted supply is
    /// zero (nothing to compare against — never divides by zero).
    pub fn locked_or_burned_bps(&self, lp_mint_summary: &MintSummary) -> Option<u16> {
        if lp_mint_summary.supply == 0 {
            return None;
        }
        let locked = match self.pool_reported_locked_lp {
            // The venue told us directly — use it, clamped to the total
            // supply in case of any rounding drift between the two
            // accounts' snapshots.
            Some(locked) => locked.min(lp_mint_summary.supply),
            // No direct figure: infer from "total minted minus what the
            // pool itself reports as circulating".
            None => {
                let circulating = self
                    .pool_reported_circulating_lp
                    .min(lp_mint_summary.supply);
                lp_mint_summary.supply - circulating
            }
        };
        Some(((locked as u128 * 10_000) / lp_mint_summary.supply as u128).min(10_000) as u16)
    }

    pub fn flags(&self, lp_mint_summary: &MintSummary) -> Vec<RiskFlag> {
        let mut flags = Vec::new();
        if lp_mint_summary.mint_authority.is_some() {
            flags.push(RiskFlag::LpMintAuthorityActive);
        }
        if let Some(locked_bps) = self.locked_or_burned_bps(lp_mint_summary) {
            if locked_bps < MOSTLY_UNLOCKED_BELOW_BPS {
                flags.push(RiskFlag::LpMostlyUnlocked { locked_bps });
            }
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lp_mint_summary(total_supply: u64, mint_authority_set: bool) -> MintSummary {
        MintSummary {
            program: types::TokenProgramKind::Legacy,
            mint_authority: mint_authority_set.then(Pubkey::new_unique),
            supply: total_supply,
            decimals: 6,
            is_initialized: true,
            freeze_authority: None,
            extensions: Vec::new(),
        }
    }

    #[test]
    fn fully_burned_lp_reports_full_locked_bps() {
        let view = LpView {
            lp_mint: Pubkey::new_unique(),
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: 0,
        };
        let bps = view
            .locked_or_burned_bps(&lp_mint_summary(1_000_000, false))
            .unwrap();
        assert_eq!(bps, 10_000);
        assert!(view.flags(&lp_mint_summary(1_000_000, false)).is_empty());
    }

    #[test]
    fn fully_circulating_lp_flags_mostly_unlocked() {
        let view = LpView {
            lp_mint: Pubkey::new_unique(),
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: 1_000_000,
        };
        let summary = lp_mint_summary(1_000_000, false);
        assert_eq!(view.locked_or_burned_bps(&summary), Some(0));
        assert!(view
            .flags(&summary)
            .contains(&RiskFlag::LpMostlyUnlocked { locked_bps: 0 }));
    }

    #[test]
    fn a_direct_locked_figure_is_preferred_over_the_circulating_proxy() {
        let view = LpView {
            lp_mint: Pubkey::new_unique(),
            pool_reported_locked_lp: Some(900_000),
            // Deliberately inconsistent with `pool_reported_circulating_lp`
            // to prove `pool_reported_locked_lp` wins when present.
            pool_reported_circulating_lp: 1_000_000,
        };
        let summary = lp_mint_summary(1_000_000, false);
        assert_eq!(view.locked_or_burned_bps(&summary), Some(9_000));
    }

    #[test]
    fn an_active_lp_mint_authority_is_flagged() {
        let view = LpView {
            lp_mint: Pubkey::new_unique(),
            pool_reported_locked_lp: Some(1_000_000),
            pool_reported_circulating_lp: 0,
        };
        let summary = lp_mint_summary(1_000_000, true);
        assert!(view
            .flags(&summary)
            .contains(&RiskFlag::LpMintAuthorityActive));
    }

    #[test]
    fn a_zero_supply_lp_mint_has_no_opinion() {
        let view = LpView {
            lp_mint: Pubkey::new_unique(),
            pool_reported_locked_lp: None,
            pool_reported_circulating_lp: 0,
        };
        assert_eq!(view.locked_or_burned_bps(&lp_mint_summary(0, false)), None);
    }
}
