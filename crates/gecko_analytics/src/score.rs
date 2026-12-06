//! A deterministic, documented long-tail risk score for one
//! [`PoolSnapshot`] — no LLM, no learned weights, same house style as
//! `signals::score` and `alpha`'s transparent-threshold scoring used
//! elsewhere in this workspace. Every input and its weight is named
//! here; nothing is a hidden constant.
//!
//! ## The four signals (each normalized to `[0.0, 1.0]`, higher = riskier)
//!
//! 1. **Illiquidity** — `fdv_usd / reserve_in_usd`. A pool whose fully
//!    diluted valuation towers over the real liquidity sitting in its
//!    pool is easy to move and easy to dump on. Capped at a ratio of
//!    500 (anything above is already maximally risky for this signal).
//! 2. **Reversal** — 1.0 if the 5-minute price move and the 24-hour
//!    price move have opposite signs (a pool pumping in the last five
//!    minutes against its own day-long trend, or vice versa), else 0.0.
//!    A simple, auditable momentum-divergence flag, not a prediction.
//! 3. **Turnover** — `volume_usd_h1 / reserve_in_usd`, capped at 5.0.
//!    How many times the pool's own liquidity traded hands in the last
//!    hour; a very thin pool with huge relative turnover is a classic
//!    long-tail/low-liquidity signature.
//! 4. **Buyer/seller imbalance** — `abs(buyers_h1 - sellers_h1) / (buyers_h1 + sellers_h1)`.
//!    A lopsided crowd (almost all buyers or almost all sellers in the
//!    last hour) often precedes a sharp move either way.
//!
//! `LongTailScore::composite` is the unweighted mean of whichever of
//! the four signals could be computed from the data actually present
//! (CoinGecko does not guarantee every field on every pool — see
//! `pool.rs`). A pool with zero computable signals gets `None`, never a
//! fabricated `0.0`.

use crate::pool::PoolSnapshot;

const ILLIQUIDITY_CAP: f64 = 500.0;
const TURNOVER_CAP: f64 = 5.0;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LongTailScore {
    pub pool_id: String,
    pub pool_name: String,
    pub illiquidity: Option<f64>,
    pub reversal: Option<f64>,
    pub turnover: Option<f64>,
    pub buyer_seller_imbalance: Option<f64>,
    /// Unweighted mean of the computable signals above, in `[0.0, 1.0]`.
    /// `None` only when every signal above is `None`.
    pub composite: Option<f64>,
    /// How many of the four signals above were actually computable —
    /// carried alongside `composite` so a report can flag a score built
    /// from only one of four signals as thin, rather than presenting it
    /// with the same confidence as a score built from all four.
    pub signals_present: u8,
}

fn illiquidity(pool: &PoolSnapshot) -> Option<f64> {
    let fdv = pool.fdv_usd?;
    let reserve = pool.reserve_in_usd?;
    if reserve <= 0.0 {
        return None;
    }
    Some((fdv / reserve).min(ILLIQUIDITY_CAP) / ILLIQUIDITY_CAP)
}

fn reversal(pool: &PoolSnapshot) -> Option<f64> {
    let short = pool.price_change_pct_m5?;
    let long = pool.price_change_pct_h24?;
    if short == 0.0 || long == 0.0 {
        return Some(0.0);
    }
    Some(if short.signum() != long.signum() {
        1.0
    } else {
        0.0
    })
}

fn turnover(pool: &PoolSnapshot) -> Option<f64> {
    let volume = pool.volume_usd_h1?;
    let reserve = pool.reserve_in_usd?;
    if reserve <= 0.0 {
        return None;
    }
    Some((volume / reserve).min(TURNOVER_CAP) / TURNOVER_CAP)
}

fn buyer_seller_imbalance(pool: &PoolSnapshot) -> Option<f64> {
    let buyers = pool.buyers_h1? as f64;
    let sellers = pool.sellers_h1? as f64;
    let total = buyers + sellers;
    if total == 0.0 {
        return None;
    }
    Some((buyers - sellers).abs() / total)
}

impl LongTailScore {
    pub fn compute(pool: &PoolSnapshot) -> Self {
        let illiquidity = illiquidity(pool);
        let reversal = reversal(pool);
        let turnover = turnover(pool);
        let buyer_seller_imbalance = buyer_seller_imbalance(pool);

        let present: Vec<f64> = [illiquidity, reversal, turnover, buyer_seller_imbalance]
            .into_iter()
            .flatten()
            .collect();

        let composite = if present.is_empty() {
            None
        } else {
            Some(present.iter().sum::<f64>() / present.len() as f64)
        };

        Self {
            pool_id: pool.id.clone(),
            pool_name: pool.name.clone(),
            illiquidity,
            reversal,
            turnover,
            buyer_seller_imbalance,
            composite,
            signals_present: present.len() as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_with(
        fdv: Option<f64>,
        reserve: Option<f64>,
        m5: Option<f64>,
        h24: Option<f64>,
        vol_h1: Option<f64>,
        buyers: Option<u64>,
        sellers: Option<u64>,
    ) -> PoolSnapshot {
        PoolSnapshot {
            id: "test".into(),
            address: "addr".into(),
            name: "T / SOL".into(),
            dex: None,
            base_token_symbol: Some("T".into()),
            pool_created_at: None,
            fdv_usd: fdv,
            reserve_in_usd: reserve,
            volume_usd_h1: vol_h1,
            volume_usd_h24: None,
            price_change_pct_m5: m5,
            price_change_pct_h1: None,
            price_change_pct_h24: h24,
            buyers_h1: buyers,
            sellers_h1: sellers,
        }
    }

    #[test]
    fn missing_every_field_yields_no_composite() {
        let pool = pool_with(None, None, None, None, None, None, None);
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.composite, None);
        assert_eq!(score.signals_present, 0);
    }

    #[test]
    fn opposite_sign_short_and_long_moves_flags_reversal() {
        let pool = pool_with(None, None, Some(5.0), Some(-20.0), None, None, None);
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.reversal, Some(1.0));
    }

    #[test]
    fn same_sign_moves_does_not_flag_reversal() {
        let pool = pool_with(None, None, Some(5.0), Some(20.0), None, None, None);
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.reversal, Some(0.0));
    }

    #[test]
    fn illiquidity_ratio_is_capped() {
        let pool = pool_with(Some(100_000_000.0), Some(1.0), None, None, None, None, None);
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.illiquidity, Some(1.0));
    }

    #[test]
    fn fully_balanced_crowd_has_zero_imbalance() {
        let pool = pool_with(None, None, None, None, None, Some(50), Some(50));
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.buyer_seller_imbalance, Some(0.0));
    }

    #[test]
    fn all_buyers_no_sellers_is_maximally_imbalanced() {
        let pool = pool_with(None, None, None, None, None, Some(50), Some(0));
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.buyer_seller_imbalance, Some(1.0));
    }

    #[test]
    fn zero_reserve_does_not_divide_by_zero() {
        let pool = pool_with(
            Some(1000.0),
            Some(0.0),
            None,
            None,
            Some(1000.0),
            None,
            None,
        );
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.illiquidity, None);
        assert_eq!(score.turnover, None);
    }

    #[test]
    fn composite_averages_only_present_signals() {
        // Only buyer/seller imbalance computable (1.0); composite must
        // equal that single value, not be diluted by absent signals.
        let pool = pool_with(None, None, None, None, None, Some(10), Some(0));
        let score = LongTailScore::compute(&pool);
        assert_eq!(score.signals_present, 1);
        assert_eq!(score.composite, Some(1.0));
    }
}
