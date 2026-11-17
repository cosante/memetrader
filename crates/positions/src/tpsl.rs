//! Take-profit and stop-loss evaluation. Pure price comparisons — no
//! I/O, no mutation of any position; [`crate::exits`] is what turns a
//! trigger into a real [`crate::ExitIntent`].

use serde::{Deserialize, Serialize};

use types::{Side, UsdMicros};

use crate::exits::ExitReason;

/// A position's take-profit and/or stop-loss levels, in fee-adjusted
/// mark price terms (callers should set these against the same
/// `fee_adjusted_price` this crate marks positions with, so a trigger
/// means "this would actually realize that P&L after the assumed exit
/// fee", not an optimistic raw-quote number).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TpSl {
    pub take_profit_usd_micros: Option<UsdMicros>,
    pub stop_loss_usd_micros: Option<UsdMicros>,
}

impl TpSl {
    pub fn new(
        take_profit_usd_micros: Option<UsdMicros>,
        stop_loss_usd_micros: Option<UsdMicros>,
    ) -> Self {
        Self {
            take_profit_usd_micros,
            stop_loss_usd_micros,
        }
    }

    pub fn take_profit_only(level: UsdMicros) -> Self {
        Self::new(Some(level), None)
    }

    pub fn stop_loss_only(level: UsdMicros) -> Self {
        Self::new(None, Some(level))
    }

    /// Whether this position is bullish (profits as price rises: spot
    /// `Buy`, perp `Long`) or bearish (profits as price falls: perp
    /// `Short`; spot never opens a bearish position, since spot `Sell`
    /// only ever closes/reduces an existing `Buy`).
    fn is_bullish(side: Side) -> bool {
        side.is_increasing()
    }

    /// Checks `mark_price` (already fee-adjusted by the caller, see
    /// [`crate::Mark::fee_adjusted_price`]) against this position's TP
    /// and SL levels for `side`. Take-profit is checked before
    /// stop-loss so a price that happens to sit exactly on both levels
    /// at once (a degenerate TP <= SL misconfiguration) is reported as
    /// the more informative "this hit TP" outcome.
    pub fn evaluate(&self, side: Side, mark_price: UsdMicros) -> Option<ExitReason> {
        let bullish = Self::is_bullish(side);
        if let Some(tp) = self.take_profit_usd_micros {
            let hit = if bullish {
                mark_price >= tp
            } else {
                mark_price <= tp
            };
            if hit {
                return Some(ExitReason::TakeProfit);
            }
        }
        if let Some(sl) = self.stop_loss_usd_micros {
            let hit = if bullish {
                mark_price <= sl
            } else {
                mark_price >= sl
            };
            if hit {
                return Some(ExitReason::StopLoss);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn a_long_take_profit_triggers_at_or_above_its_level() {
        let tpsl = TpSl::take_profit_only(usd(2.0));
        assert_eq!(
            tpsl.evaluate(Side::Buy, usd(2.0)),
            Some(ExitReason::TakeProfit)
        );
        assert_eq!(
            tpsl.evaluate(Side::Buy, usd(2.5)),
            Some(ExitReason::TakeProfit)
        );
        assert_eq!(tpsl.evaluate(Side::Buy, usd(1.99)), None);
    }

    #[test]
    fn a_long_stop_loss_triggers_at_or_below_its_level() {
        let tpsl = TpSl::stop_loss_only(usd(0.8));
        assert_eq!(
            tpsl.evaluate(Side::Long, usd(0.8)),
            Some(ExitReason::StopLoss)
        );
        assert_eq!(
            tpsl.evaluate(Side::Long, usd(0.5)),
            Some(ExitReason::StopLoss)
        );
        assert_eq!(tpsl.evaluate(Side::Long, usd(0.81)), None);
    }

    #[test]
    fn a_short_positions_tp_and_sl_are_mirrored() {
        let tpsl = TpSl::new(Some(usd(0.5)), Some(usd(1.5)));
        // Short profits as price falls: TP below entry, SL above entry.
        assert_eq!(
            tpsl.evaluate(Side::Short, usd(0.5)),
            Some(ExitReason::TakeProfit)
        );
        assert_eq!(
            tpsl.evaluate(Side::Short, usd(1.5)),
            Some(ExitReason::StopLoss)
        );
        assert_eq!(tpsl.evaluate(Side::Short, usd(1.0)), None);
    }

    #[test]
    fn neither_level_set_never_triggers() {
        let tpsl = TpSl::default();
        assert_eq!(tpsl.evaluate(Side::Buy, usd(1_000_000.0)), None);
    }

    #[test]
    fn take_profit_wins_when_both_levels_would_fire() {
        // Misconfigured TP <= SL for a long: TP checked first.
        let tpsl = TpSl::new(Some(usd(1.0)), Some(usd(2.0)));
        assert_eq!(
            tpsl.evaluate(Side::Buy, usd(1.5)),
            Some(ExitReason::TakeProfit)
        );
    }
}
