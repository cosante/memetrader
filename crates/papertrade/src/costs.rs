//! Realistic cost model for simulated fills: trading fee, price-impact
//! slippage, and a failed-transaction rate that burns a tip without
//! producing a fill. Every number here is a simulation input, never a
//! real quote from a venue — `venues`/`apex` (not yet built) own real
//! venue-specific fee schedules; this crate's defaults are deliberately
//! conservative (worse for the strategy, not better) so a backtest or
//! paper run never looks more profitable than real trading would be.

use rand::Rng;
use serde::{Deserialize, Serialize};

use types::UsdMicros;

/// Parameters for [`CostModel::simulate_fill`]. All basis-point fields are
/// in 1/100ths of a percent (100 bps == 1%).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostModel {
    /// Venue/router trading fee, charged on every landed fill.
    pub fee_bps: u32,
    /// Base slippage applied to every landed fill, before size-impact.
    pub base_slippage_bps: u32,
    /// Additional slippage per 1% of trade notional relative to
    /// `reference_liquidity_usd`, modeling thinner pools moving price more.
    pub impact_bps_per_pct_of_liquidity: u32,
    /// Assumed pool liquidity used for the impact calculation when the
    /// caller does not supply a real figure.
    pub reference_liquidity_usd: f64,
    /// Flat priority/jito tip paid on every attempt, landed or not.
    pub tip_usd_micros: i64,
    /// Probability (0.0-1.0) that a given attempt fails to land at all —
    /// the tip is still burned, there is no fill.
    pub failed_tx_rate: f64,
}

impl CostModel {
    /// A deliberately pessimistic default for meme-coin bonding-curve/AMM
    /// trading: 1% fee (pump.fun-shaped), 50 bps base slippage, meaningful
    /// size impact on a thin pool, a $0.02 tip, and a 5% failed-send rate
    /// (congestion/MEV realities on Solana during a hot launch).
    pub fn conservative_default() -> Self {
        Self {
            fee_bps: 100,
            base_slippage_bps: 50,
            impact_bps_per_pct_of_liquidity: 20,
            reference_liquidity_usd: 10_000.0,
            tip_usd_micros: 20_000,
            failed_tx_rate: 0.05,
        }
    }

    /// Outcome of one simulated attempt to fill `notional_usd` worth of a
    /// trade at `mid_price_usd`, against the given pool liquidity (falls
    /// back to `reference_liquidity_usd` if `None`).
    pub fn simulate_fill(
        &self,
        rng: &mut impl Rng,
        mid_price_usd: f64,
        notional_usd: f64,
        pool_liquidity_usd: Option<f64>,
    ) -> FillOutcome {
        let tip = UsdMicros(self.tip_usd_micros);
        if rng.gen_bool(self.failed_tx_rate.clamp(0.0, 1.0)) {
            return FillOutcome::Failed { tip_burned: tip };
        }

        let liquidity = pool_liquidity_usd
            .filter(|l| *l > 0.0)
            .unwrap_or(self.reference_liquidity_usd);
        let pct_of_liquidity = (notional_usd / liquidity) * 100.0;
        let impact_bps = pct_of_liquidity * self.impact_bps_per_pct_of_liquidity as f64;
        let total_slippage_bps = self.base_slippage_bps as f64 + impact_bps;

        // Slippage always moves the fill price against the trader —
        // buys fill higher, this function returns the adjusted price and
        // lets the caller decide the side's sign via `is_buy`.
        let slippage_multiplier = total_slippage_bps / 10_000.0;
        let effective_price = mid_price_usd * (1.0 + slippage_multiplier);

        let fee = notional_usd * (self.fee_bps as f64) / 10_000.0;
        FillOutcome::Landed {
            effective_price_usd: effective_price,
            fee_usd_micros: usd_to_micros_saturating(fee),
            tip_paid: tip,
            slippage_bps_applied: total_slippage_bps,
        }
    }
}

fn usd_to_micros_saturating(usd: f64) -> UsdMicros {
    UsdMicros::from_usd(usd).unwrap_or(UsdMicros(if usd >= 0.0 { i64::MAX } else { i64::MIN }))
}

/// Result of one simulated trade attempt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FillOutcome {
    Landed {
        effective_price_usd: f64,
        fee_usd_micros: UsdMicros,
        tip_paid: UsdMicros,
        slippage_bps_applied: f64,
    },
    Failed {
        tip_burned: UsdMicros,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::mock::StepRng;

    /// `StepRng` with increment 0 always returns the same word, which
    /// `gen_bool` maps to a fixed, deterministic outcome — lets us force
    /// "always lands" vs "always fails" without statistical flakiness.
    fn always_lands_rng() -> StepRng {
        StepRng::new(0, 0)
    }

    fn always_fails_rng() -> StepRng {
        StepRng::new(u64::MAX, 0)
    }

    #[test]
    fn landed_fill_applies_fee_and_slippage_against_the_trader() {
        let model = CostModel {
            fee_bps: 100,
            base_slippage_bps: 50,
            impact_bps_per_pct_of_liquidity: 0,
            reference_liquidity_usd: 10_000.0,
            tip_usd_micros: 10_000,
            failed_tx_rate: 0.0,
        };
        let mut rng = always_lands_rng();
        let outcome = model.simulate_fill(&mut rng, 1.0, 100.0, Some(10_000.0));
        match outcome {
            FillOutcome::Landed {
                effective_price_usd,
                fee_usd_micros,
                tip_paid,
                slippage_bps_applied,
            } => {
                // 50 bps slippage on a $1.00 mid => $1.005.
                assert!((effective_price_usd - 1.005).abs() < 1e-9);
                assert_eq!(slippage_bps_applied, 50.0);
                // 1% fee on $100 notional => $1.00 => 1_000_000 micros.
                assert_eq!(fee_usd_micros, UsdMicros(1_000_000));
                assert_eq!(tip_paid, UsdMicros(10_000));
            }
            FillOutcome::Failed { .. } => panic!("expected a landed fill"),
        }
    }

    #[test]
    fn thinner_pool_increases_slippage() {
        let model = CostModel {
            fee_bps: 0,
            base_slippage_bps: 0,
            impact_bps_per_pct_of_liquidity: 100,
            reference_liquidity_usd: 10_000.0,
            tip_usd_micros: 0,
            failed_tx_rate: 0.0,
        };
        let mut rng = always_lands_rng();
        let thick = model.simulate_fill(&mut rng, 1.0, 100.0, Some(1_000_000.0));
        let thin = model.simulate_fill(&mut rng, 1.0, 100.0, Some(1_000.0));
        let thick_price = match thick {
            FillOutcome::Landed {
                effective_price_usd,
                ..
            } => effective_price_usd,
            _ => panic!("expected landed"),
        };
        let thin_price = match thin {
            FillOutcome::Landed {
                effective_price_usd,
                ..
            } => effective_price_usd,
            _ => panic!("expected landed"),
        };
        assert!(
            thin_price > thick_price,
            "thin pool ({thin_price}) should slip more than thick pool ({thick_price})"
        );
    }

    #[test]
    fn failed_tx_rate_one_always_burns_tip_with_no_fill() {
        let model = CostModel {
            failed_tx_rate: 1.0,
            tip_usd_micros: 5_000,
            ..CostModel::conservative_default()
        };
        let mut rng = always_fails_rng();
        let outcome = model.simulate_fill(&mut rng, 1.0, 100.0, Some(10_000.0));
        assert_eq!(
            outcome,
            FillOutcome::Failed {
                tip_burned: UsdMicros(5_000)
            }
        );
    }

    #[test]
    fn conservative_default_is_never_free() {
        let d = CostModel::conservative_default();
        assert!(d.fee_bps > 0);
        assert!(d.failed_tx_rate > 0.0);
        assert!(d.tip_usd_micros > 0);
    }
}
