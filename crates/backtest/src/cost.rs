//! Fee, tip, and impact cost model. Every backtested trade pays this
//! model's round-trip cost before its return counts toward a
//! [`crate::BacktestReport`] — there is no "fantasy fill" path in this
//! crate that skips it.

use serde::{Deserialize, Serialize};

/// All three components in basis points of notional, charged once on
/// the way in and once on the way out (so [`Self::round_trip_bps`] is
/// double the sum of the three fields).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostModel {
    pub fee_bps: u32,
    pub tip_bps: u32,
    pub impact_bps: u32,
}

impl CostModel {
    pub const fn zero() -> Self {
        Self {
            fee_bps: 0,
            tip_bps: 0,
            impact_bps: 0,
        }
    }

    pub fn one_leg_bps(&self) -> u32 {
        self.fee_bps + self.tip_bps + self.impact_bps
    }

    pub fn round_trip_bps(&self) -> u32 {
        self.one_leg_bps() * 2
    }

    /// Subtracts this model's round-trip cost (as a fraction) from a
    /// raw per-trade return. Never floors at zero — a cost-eaten trade
    /// is allowed to show as a real loss, which is exactly what
    /// `tests/costs_bite.rs` checks for.
    pub fn apply_to_return(&self, raw_return: f64) -> f64 {
        raw_return - (self.round_trip_bps() as f64 / 10_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_cost_leaves_the_return_untouched() {
        let model = CostModel::zero();
        assert_eq!(model.apply_to_return(0.05), 0.05);
    }

    #[test]
    fn a_real_cost_model_eats_into_the_return() {
        let model = CostModel {
            fee_bps: 30,
            tip_bps: 10,
            impact_bps: 10,
        };
        assert_eq!(model.round_trip_bps(), 100);
        assert!((model.apply_to_return(0.0) - (-0.01)).abs() < 1e-9);
    }
}
