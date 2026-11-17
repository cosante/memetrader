//! Trailing stop state. Ratchets a high-water (long) or low-water
//! (short) mark as price moves favorably, and reports a trigger once
//! price gives back `trail_bps` basis points from that extreme.

use serde::{Deserialize, Serialize};

use types::{Side, UsdMicros};

use crate::error::{PositionError, PositionResult};
use crate::exits::ExitReason;

/// A trailing stop armed at `entry_price`, trailing by `trail_bps`
/// basis points behind the best price seen since arming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrailingStop {
    pub side: Side,
    /// Basis points (1 bps = 0.01%) the stop trails behind the extreme.
    pub trail_bps: u32,
    /// The best price seen so far (highest for a bullish side, lowest
    /// for a bearish side). Starts at the entry price.
    pub extreme_usd_micros: UsdMicros,
}

impl TrailingStop {
    pub fn new(side: Side, trail_bps: u32, entry_price_usd_micros: UsdMicros) -> Self {
        Self {
            side,
            trail_bps,
            extreme_usd_micros: entry_price_usd_micros,
        }
    }

    fn is_bullish(&self) -> bool {
        self.side.is_increasing()
    }

    /// The price at which this stop currently triggers, given its
    /// current extreme.
    pub fn stop_price(&self) -> PositionResult<UsdMicros> {
        if self.trail_bps > 10_000 {
            return Err(PositionError::invalid(
                "trail_bps",
                "must not exceed 10000 (100%)",
            ));
        }
        let extreme = self.extreme_usd_micros.0 as i128;
        if extreme < 0 {
            return Ok(self.extreme_usd_micros);
        }
        let stop = if self.is_bullish() {
            // Below the high-water mark.
            extreme
                .checked_mul(10_000 - self.trail_bps as i128)
                .ok_or(PositionError::overflow("trailing_stop_price"))?
                / 10_000
        } else {
            // Above the low-water mark.
            extreme
                .checked_mul(10_000 + self.trail_bps as i128)
                .ok_or(PositionError::overflow("trailing_stop_price"))?
                / 10_000
        };
        if stop > i64::MAX as i128 || stop < i64::MIN as i128 {
            return Err(PositionError::overflow("trailing_stop_price"));
        }
        Ok(UsdMicros(stop as i64))
    }

    /// Read-only check of whether `mark_price` has crossed this stop's
    /// *current* stop price, without ratcheting the extreme. Used by
    /// both [`Self::update`] (after it ratchets) and
    /// [`crate::exits::DefaultExitPolicy`] (reading an already-ratcheted
    /// stop against the last stored mark, no mutation needed there).
    pub fn is_triggered(&self, mark_price: UsdMicros) -> PositionResult<bool> {
        let stop_price = self.stop_price()?;
        Ok(if self.is_bullish() {
            mark_price <= stop_price
        } else {
            mark_price >= stop_price
        })
    }

    /// Ratchets `extreme_usd_micros` toward `mark_price` if it improved,
    /// then reports whether `mark_price` has now crossed the resulting
    /// stop price. Mutates `self` in place (the extreme only ever moves
    /// favorably, never backward) and returns the exit reason when
    /// triggered.
    pub fn update(&mut self, mark_price: UsdMicros) -> PositionResult<Option<ExitReason>> {
        let improved = if self.is_bullish() {
            mark_price > self.extreme_usd_micros
        } else {
            mark_price < self.extreme_usd_micros
        };
        if improved {
            self.extreme_usd_micros = mark_price;
        }
        Ok(self
            .is_triggered(mark_price)?
            .then_some(ExitReason::TrailingStop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn a_long_trailing_stop_starts_below_entry_by_trail_bps() {
        let trailing = TrailingStop::new(Side::Buy, 1_000, usd(1.0)); // 10%
        assert_eq!(trailing.stop_price().unwrap(), usd(0.9));
    }

    #[test]
    fn a_long_trailing_stop_ratchets_up_on_new_highs() {
        let mut trailing = TrailingStop::new(Side::Buy, 1_000, usd(1.0));
        assert_eq!(trailing.update(usd(2.0)).unwrap(), None);
        assert_eq!(trailing.extreme_usd_micros, usd(2.0));
        assert_eq!(trailing.stop_price().unwrap(), usd(1.8));
    }

    #[test]
    fn a_long_trailing_stop_never_ratchets_down_on_a_dip() {
        let mut trailing = TrailingStop::new(Side::Buy, 1_000, usd(2.0));
        // 1.9 is a real dip below the 2.0 extreme but still above the
        // 1.8 stop (10% below 2.0), so it must not trigger.
        assert_eq!(trailing.update(usd(1.9)).unwrap(), None);
        // Extreme stays at 2.0 even though price dipped to 1.9 (still
        // above the 1.8 stop).
        assert_eq!(trailing.extreme_usd_micros, usd(2.0));
    }

    #[test]
    fn a_long_trailing_stop_triggers_once_price_gives_back_enough() {
        let mut trailing = TrailingStop::new(Side::Buy, 1_000, usd(2.0));
        // Stop sits at 1.8; a drop to 1.8 exactly triggers.
        assert_eq!(
            trailing.update(usd(1.8)).unwrap(),
            Some(ExitReason::TrailingStop)
        );
    }

    #[test]
    fn a_short_trailing_stop_ratchets_down_on_new_lows_and_triggers_on_a_rise() {
        let mut trailing = TrailingStop::new(Side::Short, 1_000, usd(1.0));
        assert_eq!(trailing.stop_price().unwrap(), usd(1.1));
        assert_eq!(trailing.update(usd(0.5)).unwrap(), None);
        assert_eq!(trailing.extreme_usd_micros, usd(0.5));
        assert_eq!(trailing.stop_price().unwrap(), usd(0.55));
        assert_eq!(
            trailing.update(usd(0.55)).unwrap(),
            Some(ExitReason::TrailingStop)
        );
    }

    #[test]
    fn trail_bps_above_10000_is_rejected() {
        let trailing = TrailingStop::new(Side::Buy, 10_001, usd(1.0));
        assert!(trailing.stop_price().is_err());
    }
}
