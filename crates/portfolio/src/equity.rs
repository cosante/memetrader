//! Equity: cash plus every open/accumulating position's net P&L
//! (realized so far, plus unrealized at its last mark, minus the fees
//! and tips `positions::PositionPnl` already itemizes), minus nothing
//! else — fees and tips are never double-subtracted here because
//! `positions::PositionPnl::net_usd_micros` already nets them out per
//! position before this module ever sums anything.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use positions::PositionPnl;
use types::UsdMicros;

use crate::error::{PortfolioError, PortfolioResult};

/// One point-in-time equity figure: cash on hand plus the net
/// (realized + unrealized, after fees and tips) value of every
/// position this portfolio is tracking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Equity {
    pub cash_usd_micros: UsdMicros,
    /// Sum of every tracked position's `PositionPnl::net_usd_micros()`.
    /// Positive when the book is net up, negative when it is net down
    /// — never silently floored at zero.
    pub positions_net_usd_micros: UsdMicros,
    pub computed_at: DateTime<Utc>,
}

impl Equity {
    /// Sums `cash_usd_micros` with every pnl's
    /// `net_usd_micros()` to produce the single number the daily
    /// report and the sizer both read: "what is this book actually
    /// worth right now, after what it has cost to trade".
    pub fn from_positions(
        cash_usd_micros: UsdMicros,
        pnls: &[PositionPnl],
        computed_at: DateTime<Utc>,
    ) -> PortfolioResult<Self> {
        let mut positions_net_usd_micros = UsdMicros::ZERO;
        for pnl in pnls {
            let net = pnl
                .net_usd_micros()
                .map_err(|_| PortfolioError::overflow("equity_position_net"))?;
            positions_net_usd_micros = (positions_net_usd_micros + net)
                .map_err(|_| PortfolioError::overflow("equity_sum"))?;
        }
        Ok(Self {
            cash_usd_micros,
            positions_net_usd_micros,
            computed_at,
        })
    }

    /// The single equity number: cash plus the book's net P&L. A
    /// position whose fees exceed its raw gain correctly pulls this
    /// below `cash_usd_micros`, never above what actually happened.
    pub fn total_usd_micros(&self) -> PortfolioResult<UsdMicros> {
        (self.cash_usd_micros + self.positions_net_usd_micros)
            .map_err(|_| PortfolioError::overflow("equity_total"))
    }
}

/// One equity observation in a time series, used by [`crate::drawdown`]
/// to compute peak-to-trough and daily drawdown. Deliberately smaller
/// than [`Equity`] itself — a drawdown series only ever needs the
/// total, not the cash/positions split that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EquityPoint {
    pub at: DateTime<Utc>,
    pub total_usd_micros: UsdMicros,
}

impl EquityPoint {
    pub fn from_equity(equity: &Equity) -> PortfolioResult<Self> {
        Ok(Self {
            at: equity.computed_at,
            total_usd_micros: equity.total_usd_micros()?,
        })
    }

    pub fn now(total_usd_micros: UsdMicros) -> Self {
        Self {
            at: Utc::now(),
            total_usd_micros,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::PositionId;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    fn pnl(realized: f64, unrealized: f64, fees: f64, tips: f64) -> PositionPnl {
        PositionPnl {
            position_id: PositionId::new(),
            realized_usd_micros: usd(realized),
            unrealized_usd_micros: usd(unrealized),
            fees_usd_micros: usd(fees),
            tips_usd_micros: usd(tips),
        }
    }

    #[test]
    fn equity_is_cash_plus_net_pnl_across_every_position() {
        let now = Utc::now();
        let pnls = vec![pnl(10.0, 5.0, 1.0, 0.5), pnl(-2.0, 0.0, 0.1, 0.0)];
        let equity = Equity::from_positions(usd(1_000.0), &pnls, now).unwrap();
        // Position 1 net: 10 + 5 - 1 - 0.5 = 13.5
        // Position 2 net: -2 + 0 - 0.1 - 0 = -2.1
        // Total: 1000 + 13.5 - 2.1 = 1011.4
        assert_eq!(equity.total_usd_micros().unwrap(), usd(1_011.4));
    }

    #[test]
    fn a_book_whose_fees_exceed_its_gain_pulls_equity_below_cash() {
        let now = Utc::now();
        let pnls = vec![pnl(1.0, 0.0, 2.0, 0.0)];
        let equity = Equity::from_positions(usd(100.0), &pnls, now).unwrap();
        assert!(equity.total_usd_micros().unwrap() < usd(100.0));
    }

    #[test]
    fn zero_positions_leaves_equity_as_cash() {
        let now = Utc::now();
        let equity = Equity::from_positions(usd(500.0), &[], now).unwrap();
        assert_eq!(equity.total_usd_micros().unwrap(), usd(500.0));
    }
}
