//! Realized and unrealized P&L after fees and tips. Pure math over
//! values this crate already tracks (`book`'s [`crate::ManagedPosition`],
//! `mark`'s [`crate::Mark`]) — no I/O.
//!
//! Follows the same unit convention `types::position::average_in`
//! already established: `size_token_amount * price_usd_micros` is
//! treated as a consistent cost figure without a separate mint-decimals
//! normalization step (that belongs to `decode`, not a workspace
//! dependency of this crate) — the same simplification keeps a fill's
//! weighted average entry price and this module's P&L figures using
//! the same units throughout.

use serde::{Deserialize, Serialize};

use types::{PositionId, Side, UsdMicros};

use crate::book::ManagedPosition;
use crate::error::{PositionError, PositionResult};

/// A full P&L breakdown for one position at a point in time — the same
/// itemization `types::PnlSnapshot` uses workspace-wide (realized,
/// unrealized, fees, tips kept apart so a report can show *why* a
/// position's net number is what it is).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionPnl {
    pub position_id: PositionId,
    pub realized_usd_micros: UsdMicros,
    pub unrealized_usd_micros: UsdMicros,
    pub fees_usd_micros: UsdMicros,
    pub tips_usd_micros: UsdMicros,
}

impl PositionPnl {
    /// Realized plus unrealized, minus every itemized cost. A
    /// break-even trade (zero realized/unrealized) with any nonzero
    /// fee or tip always nets negative here — fees are never silently
    /// absorbed into "no change".
    pub fn net_usd_micros(&self) -> PositionResult<UsdMicros> {
        let gross = (self.realized_usd_micros + self.unrealized_usd_micros)
            .map_err(|_| PositionError::overflow("pnl_net"))?;
        let after_fees =
            (gross - self.fees_usd_micros).map_err(|_| PositionError::overflow("pnl_net"))?;
        (after_fees - self.tips_usd_micros).map_err(|_| PositionError::overflow("pnl_net"))
    }
}

fn checked_price_diff_value(
    side: Side,
    size_token_amount: u64,
    entry_price_usd_micros: UsdMicros,
    other_price_usd_micros: UsdMicros,
) -> PositionResult<UsdMicros> {
    let bullish = side.is_increasing();
    let size = size_token_amount as i128;
    let diff = if bullish {
        other_price_usd_micros.0 as i128 - entry_price_usd_micros.0 as i128
    } else {
        entry_price_usd_micros.0 as i128 - other_price_usd_micros.0 as i128
    };
    let value = size
        .checked_mul(diff)
        .ok_or(PositionError::overflow("pnl_price_diff_value"))?;
    if value > i64::MAX as i128 || value < i64::MIN as i128 {
        return Err(PositionError::overflow("pnl_price_diff_value"));
    }
    Ok(UsdMicros(value as i64))
}

/// Unrealized P&L on a position's current open size, marked at
/// `mark_price_usd_micros` (already fee-adjusted by the caller — see
/// [`crate::Mark::fee_adjusted_price`]).
pub fn unrealized_usd_micros(
    side: Side,
    open_size_token_amount: u64,
    avg_entry_price_usd_micros: UsdMicros,
    mark_price_usd_micros: UsdMicros,
) -> PositionResult<UsdMicros> {
    checked_price_diff_value(
        side,
        open_size_token_amount,
        avg_entry_price_usd_micros,
        mark_price_usd_micros,
    )
}

/// Realized P&L from reducing (or fully closing) `reduced_size_token_amount`
/// of a position at `exit_price_usd_micros`, against its current
/// `avg_entry_price_usd_micros`. Called once per reducing fill —
/// `book`/`lib.rs` accumulate the result into
/// [`ManagedPosition::realized_usd_micros`].
pub fn realized_usd_micros(
    side: Side,
    reduced_size_token_amount: u64,
    avg_entry_price_usd_micros: UsdMicros,
    exit_price_usd_micros: UsdMicros,
) -> PositionResult<UsdMicros> {
    checked_price_diff_value(
        side,
        reduced_size_token_amount,
        avg_entry_price_usd_micros,
        exit_price_usd_micros,
    )
}

/// A full [`PositionPnl`] for `managed`, using `mark_price_usd_micros`
/// (already fee-adjusted) for the unrealized leg and `managed`'s own
/// accumulated realized/fees/tips for the rest.
pub fn snapshot(
    managed: &ManagedPosition,
    mark_price_usd_micros: UsdMicros,
) -> PositionResult<PositionPnl> {
    let unrealized = if managed.position.is_open() {
        unrealized_usd_micros(
            managed.position.side,
            managed.position.size_token_amount,
            managed.position.avg_entry_price_usd_micros,
            mark_price_usd_micros,
        )?
    } else {
        UsdMicros::ZERO
    };
    Ok(PositionPnl {
        position_id: managed.position.id,
        realized_usd_micros: managed.realized_usd_micros,
        unrealized_usd_micros: unrealized,
        fees_usd_micros: managed.fees_usd_micros,
        tips_usd_micros: managed.tips_usd_micros,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn a_long_position_marked_above_entry_is_unrealized_profit() {
        let pnl = unrealized_usd_micros(Side::Buy, 1_000, usd(1.0), usd(1.5)).unwrap();
        assert_eq!(pnl, usd(500.0));
    }

    #[test]
    fn a_long_position_marked_below_entry_is_unrealized_loss() {
        let pnl = unrealized_usd_micros(Side::Long, 1_000, usd(1.0), usd(0.8)).unwrap();
        assert_eq!(pnl, usd(-200.0));
    }

    #[test]
    fn a_short_position_profits_as_price_falls() {
        let pnl = unrealized_usd_micros(Side::Short, 1_000, usd(1.0), usd(0.5)).unwrap();
        assert_eq!(pnl, usd(500.0));
    }

    #[test]
    fn realized_pnl_uses_the_same_math_as_unrealized() {
        let realized = realized_usd_micros(Side::Buy, 500, usd(1.0), usd(1.2)).unwrap();
        assert_eq!(realized, usd(100.0));
    }

    #[test]
    fn net_pnl_subtracts_fees_and_tips_from_gross() {
        let pnl = PositionPnl {
            position_id: PositionId::new(),
            realized_usd_micros: usd(10.0),
            unrealized_usd_micros: UsdMicros::ZERO,
            fees_usd_micros: usd(2.0),
            tips_usd_micros: usd(1.0),
        };
        assert_eq!(pnl.net_usd_micros().unwrap(), usd(7.0));
    }

    #[test]
    fn a_break_even_round_trip_with_fees_nets_negative_not_zero() {
        let pnl = PositionPnl {
            position_id: PositionId::new(),
            realized_usd_micros: UsdMicros::ZERO,
            unrealized_usd_micros: UsdMicros::ZERO,
            fees_usd_micros: usd(0.5),
            tips_usd_micros: usd(0.1),
        };
        let net = pnl.net_usd_micros().unwrap();
        assert!(net.as_usd() < 0.0);
        assert_eq!(net, usd(-0.6));
    }
}
