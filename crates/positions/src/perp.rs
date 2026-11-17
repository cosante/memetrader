//! Perp position shape (ApeX Omni — see `types::venue`'s own doc
//! comment: "Apex" always means ApeX Omni, never any other similarly
//! named site), tracked next to the spot [`types::Position`] shape
//! `book.rs` owns.
//!
//! **Simplified liquidation estimate, documented, not hidden.**
//! [`PerpPosition::liquidation_price_estimate`] uses the textbook
//! `entry * (1 ± 1/leverage)` formula, not ApeX Omni's real
//! maintenance-margin-rate formula (which also factors in funding,
//! unrealized P&L on other positions in the same margin account, and a
//! venue-specific maintenance margin rate table this crate has no
//! dependency that could fetch) — same "a from-scratch reimplementation
//! of a venue's real formula would be exactly the kind of silently-wrong
//! fake-real protocol this project's conventions forbid" reasoning
//! `cxx_hotpath`'s `README.md` already used for its own two documented
//! deviations. Treat this estimate as a rough risk signal, never as the
//! venue's real liquidation price.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{PositionId, Side, UsdMicros};

use crate::error::{PositionError, PositionResult};
use crate::pnl;

/// A perp position on ApeX Omni. `symbol` is the perp market (e.g.
/// `"BTC-USD"`), matching `types::PerpIntent::symbol`'s own shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerpPosition {
    pub id: PositionId,
    pub symbol: String,
    pub side: Side,
    pub size_contracts: u64,
    pub entry_price_usd_micros: UsdMicros,
    pub leverage: f64,
    pub margin_usd_micros: UsdMicros,
    pub opened_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

impl PerpPosition {
    /// Builds a new perp position, deriving `margin_usd_micros` as
    /// `notional / leverage` rather than requiring the caller to do
    /// that arithmetic themselves.
    pub fn open(
        symbol: impl Into<String>,
        side: Side,
        size_contracts: u64,
        entry_price_usd_micros: UsdMicros,
        leverage: f64,
    ) -> PositionResult<Self> {
        if !leverage.is_finite() || leverage <= 0.0 {
            return Err(PositionError::invalid(
                "leverage",
                "must be finite and greater than zero",
            ));
        }
        let mut position = Self {
            id: PositionId::new(),
            symbol: symbol.into(),
            side,
            size_contracts,
            entry_price_usd_micros,
            leverage,
            margin_usd_micros: UsdMicros::ZERO,
            opened_at: Utc::now(),
            closed_at: None,
        };
        let notional = position.notional_usd_micros()?;
        position.margin_usd_micros = UsdMicros((notional.0 as f64 / leverage).round() as i64);
        Ok(position)
    }

    pub fn is_open(&self) -> bool {
        self.closed_at.is_none() && self.size_contracts > 0
    }

    /// `size_contracts * entry_price_usd_micros`, same no-decimals
    /// convention `pnl.rs`/`types::position::average_in` already use.
    pub fn notional_usd_micros(&self) -> PositionResult<UsdMicros> {
        let value = (self.size_contracts as i128)
            .checked_mul(self.entry_price_usd_micros.0 as i128)
            .ok_or(PositionError::overflow("perp_notional"))?;
        if value > i64::MAX as i128 {
            return Err(PositionError::overflow("perp_notional"));
        }
        Ok(UsdMicros(value as i64))
    }

    pub fn unrealized_pnl_usd_micros(
        &self,
        mark_price_usd_micros: UsdMicros,
    ) -> PositionResult<UsdMicros> {
        pnl::unrealized_usd_micros(
            self.side,
            self.size_contracts,
            self.entry_price_usd_micros,
            mark_price_usd_micros,
        )
    }

    /// See the module doc comment: a rough `entry * (1 ± 1/leverage)`
    /// estimate, never ApeX Omni's real liquidation price.
    pub fn liquidation_price_estimate(&self) -> PositionResult<UsdMicros> {
        let entry = self.entry_price_usd_micros.as_usd();
        let fraction = 1.0 / self.leverage;
        let estimate = if self.side.is_increasing() {
            entry * (1.0 - fraction)
        } else {
            entry * (1.0 + fraction)
        };
        let estimate = estimate.max(0.0);
        UsdMicros::from_usd(estimate)
            .map_err(|_| PositionError::overflow("perp_liquidation_estimate"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn opening_derives_margin_from_notional_and_leverage() {
        let position = PerpPosition::open("BTC-USD", Side::Long, 10, usd(100.0), 5.0).unwrap();
        assert_eq!(position.notional_usd_micros().unwrap(), usd(1_000.0));
        assert_eq!(position.margin_usd_micros, usd(200.0));
    }

    #[test]
    fn a_zero_or_negative_leverage_is_rejected() {
        assert!(PerpPosition::open("BTC-USD", Side::Long, 1, usd(1.0), 0.0).is_err());
        assert!(PerpPosition::open("BTC-USD", Side::Long, 1, usd(1.0), -2.0).is_err());
    }

    #[test]
    fn a_long_liquidation_estimate_sits_below_entry() {
        let position = PerpPosition::open("BTC-USD", Side::Long, 1, usd(100.0), 10.0).unwrap();
        // entry * (1 - 1/10) = 90
        assert_eq!(position.liquidation_price_estimate().unwrap(), usd(90.0));
    }

    #[test]
    fn a_short_liquidation_estimate_sits_above_entry() {
        let position = PerpPosition::open("BTC-USD", Side::Short, 1, usd(100.0), 10.0).unwrap();
        // entry * (1 + 1/10) = 110
        assert_eq!(position.liquidation_price_estimate().unwrap(), usd(110.0));
    }

    #[test]
    fn unrealized_pnl_matches_the_shared_pnl_math() {
        let position = PerpPosition::open("BTC-USD", Side::Long, 10, usd(100.0), 5.0).unwrap();
        let pnl = position.unrealized_pnl_usd_micros(usd(110.0)).unwrap();
        assert_eq!(pnl, usd(100.0));
    }

    #[test]
    fn a_fresh_position_is_open_and_a_closed_one_is_not() {
        let mut position = PerpPosition::open("BTC-USD", Side::Long, 10, usd(100.0), 5.0).unwrap();
        assert!(position.is_open());
        position.closed_at = Some(Utc::now());
        assert!(!position.is_open());
    }
}
