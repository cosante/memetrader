//! Per-line budgets (trading, launch, farm, posts). Distinct from
//! `caps.rs`: a cap bounds one trade/position; a budget bounds how
//! much a whole line of activity may spend in a day, independent of
//! how many individual actions that spend is spread across.
//!
//! Defaults to zero on every line — an owner who has not yet set a
//! budget for, say, `farm` gets "spend nothing on farming", not an
//! implicit unlimited allowance.

use serde::{Deserialize, Serialize};
use types::UsdMicros;

// `UsdMicros` (FP-01 `types`) does not derive `Default`, so each field
// below names an explicit zero-returning default function rather than
// using bare `#[serde(default)]`.
fn zero_usd_micros() -> UsdMicros {
    UsdMicros::ZERO
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Budget {
    #[serde(default = "zero_usd_micros")]
    pub trading_usd_micros_per_day: UsdMicros,
    #[serde(default = "zero_usd_micros")]
    pub launch_usd_micros_per_day: UsdMicros,
    #[serde(default = "zero_usd_micros")]
    pub farm_usd_micros_per_day: UsdMicros,
    #[serde(default = "zero_usd_micros")]
    pub posts_usd_micros_per_day: UsdMicros,
}

impl Budget {
    pub fn zero() -> Self {
        Self {
            trading_usd_micros_per_day: UsdMicros::ZERO,
            launch_usd_micros_per_day: UsdMicros::ZERO,
            farm_usd_micros_per_day: UsdMicros::ZERO,
            posts_usd_micros_per_day: UsdMicros::ZERO,
        }
    }

    pub fn permits_trading_spend(&self, spent_so_far: UsdMicros, additional: UsdMicros) -> bool {
        match spent_so_far + additional {
            Ok(total) => total.0 <= self.trading_usd_micros_per_day.0,
            // An overflowing sum is never a permitted spend.
            Err(_) => false,
        }
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self::zero()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_budget_is_zero_on_every_line() {
        let budget = Budget::default();
        assert_eq!(budget.trading_usd_micros_per_day, UsdMicros::ZERO);
        assert_eq!(budget.launch_usd_micros_per_day, UsdMicros::ZERO);
        assert_eq!(budget.farm_usd_micros_per_day, UsdMicros::ZERO);
        assert_eq!(budget.posts_usd_micros_per_day, UsdMicros::ZERO);
    }

    #[test]
    fn zero_budget_permits_no_trading_spend() {
        let budget = Budget::zero();
        assert!(!budget.permits_trading_spend(UsdMicros::ZERO, UsdMicros(1)));
    }

    #[test]
    fn permits_spend_up_to_and_including_the_daily_line() {
        let budget = Budget {
            trading_usd_micros_per_day: UsdMicros::from_usd(10.0).unwrap(),
            ..Budget::zero()
        };
        let already_spent = UsdMicros::from_usd(7.0).unwrap();
        assert!(budget.permits_trading_spend(already_spent, UsdMicros::from_usd(3.0).unwrap()));
        assert!(
            !budget.permits_trading_spend(already_spent, UsdMicros::from_usd(3.000001).unwrap())
        );
    }
}
