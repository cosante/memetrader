//! Compounding state: grow size only after realized profits, if the
//! owner enables it. A flat or underwater book always sizes at the
//! un-grown baseline — this module never shrinks below 1.0x on its
//! own; any shrinking happens through `caps`/`correlation`, not here.

use serde::{Deserialize, Serialize};

use types::UsdMicros;

use crate::error::SizingResult;
use crate::CompoundingRule;

/// Tracks the equity baseline compounding grows from, and whether the
/// owner has turned compounding on at all.
/// `starting_equity_usd_micros` is set once by whoever constructs
/// this (typically a strategy loop at session start, or the last time
/// the owner reset the baseline) — this crate never re-derives it on
/// its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CompoundingState {
    pub starting_equity_usd_micros: UsdMicros,
    pub enabled: bool,
}

impl CompoundingState {
    pub fn new(starting_equity_usd_micros: UsdMicros, enabled: bool) -> Self {
        Self {
            starting_equity_usd_micros,
            enabled,
        }
    }

    /// Convenience for the common "owner has not opted in yet" case.
    pub fn disabled(starting_equity_usd_micros: UsdMicros) -> Self {
        Self::new(starting_equity_usd_micros, false)
    }
}

/// The one real [`CompoundingRule`] this crate ships: grows the
/// sizing multiplier in direct proportion to realized profit above
/// `starting_equity_usd_micros`. A flat book, a book still underwater,
/// or compounding left disabled all multiply by exactly `1.0` — never
/// below it, per this module's own doc comment.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProfitLockedCompounding;

impl CompoundingRule for ProfitLockedCompounding {
    fn growth_multiplier(
        &self,
        state: &CompoundingState,
        current_equity_usd_micros: UsdMicros,
    ) -> SizingResult<f64> {
        if !state.enabled {
            return Ok(1.0);
        }
        if state.starting_equity_usd_micros.0 <= 0 {
            // No real baseline to grow from; behave as if disabled
            // rather than dividing by zero or guessing a baseline.
            return Ok(1.0);
        }
        let profit = current_equity_usd_micros.0 - state.starting_equity_usd_micros.0;
        if profit <= 0 {
            return Ok(1.0);
        }
        let growth = profit as f64 / state.starting_equity_usd_micros.0 as f64;
        Ok(1.0 + growth)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn disabled_compounding_always_multiplies_by_one() {
        let state = CompoundingState::disabled(usd(1_000.0));
        let multiplier = ProfitLockedCompounding
            .growth_multiplier(&state, usd(5_000.0))
            .unwrap();
        assert_eq!(multiplier, 1.0);
    }

    #[test]
    fn enabled_but_flat_equity_multiplies_by_one() {
        let state = CompoundingState::new(usd(1_000.0), true);
        let multiplier = ProfitLockedCompounding
            .growth_multiplier(&state, usd(1_000.0))
            .unwrap();
        assert_eq!(multiplier, 1.0);
    }

    #[test]
    fn enabled_and_underwater_never_drops_below_one() {
        let state = CompoundingState::new(usd(1_000.0), true);
        let multiplier = ProfitLockedCompounding
            .growth_multiplier(&state, usd(500.0))
            .unwrap();
        assert_eq!(multiplier, 1.0);
    }

    #[test]
    fn enabled_and_profitable_grows_proportionally_to_the_realized_gain() {
        let state = CompoundingState::new(usd(1_000.0), true);
        let multiplier = ProfitLockedCompounding
            .growth_multiplier(&state, usd(1_500.0))
            .unwrap();
        assert_eq!(multiplier, 1.5);
    }

    #[test]
    fn a_zero_starting_baseline_behaves_as_disabled_not_a_divide_by_zero() {
        let state = CompoundingState::new(UsdMicros::ZERO, true);
        let multiplier = ProfitLockedCompounding
            .growth_multiplier(&state, usd(1_000.0))
            .unwrap();
        assert_eq!(multiplier, 1.0);
    }
}
