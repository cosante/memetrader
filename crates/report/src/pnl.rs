//! Trading P&L section: equity, exposure, and drawdown, read straight
//! from `portfolio::PortfolioView` — this module never re-derives any
//! of those numbers itself.

use serde::{Deserialize, Serialize};

use crate::error::ReportResult;

/// The trading P&L section of one [`crate::DailyReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PnlSection {
    pub equity_usd_micros: types::UsdMicros,
    pub cash_usd_micros: types::UsdMicros,
    pub exposure: portfolio::Exposure,
    /// `None` when the portfolio view has not recorded enough equity
    /// history yet for a real peak-to-trough figure — never a faked
    /// zero-drawdown placeholder.
    pub drawdown: Option<portfolio::Drawdown>,
}

/// Builds a [`PnlSection`] from whatever `portfolio` currently reports.
/// `drawdown()`'s `NoHistory` error is treated as "not available yet"
/// (`None`), not propagated — every other `PortfolioError` still is.
pub fn build_pnl_section(portfolio: &dyn portfolio::PortfolioView) -> ReportResult<PnlSection> {
    let equity = portfolio.equity()?;
    let exposure = portfolio.exposure()?;
    let drawdown = match portfolio.drawdown() {
        Ok(d) => Some(d),
        Err(portfolio::PortfolioError::NoHistory) => None,
        Err(other) => return Err(other.into()),
    };

    Ok(PnlSection {
        equity_usd_micros: equity.total_usd_micros()?,
        cash_usd_micros: portfolio.cash_usd_micros(),
        exposure,
        drawdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use types::UsdMicros;

    #[test]
    fn a_fresh_portfolio_has_no_drawdown_history_yet() {
        let portfolio = portfolio::DefaultPortfolio::new(
            Arc::new(positions::DefaultPositionManager::new()),
            UsdMicros::from_usd(1_000.0).unwrap(),
        );
        let section = build_pnl_section(&portfolio).unwrap();
        assert_eq!(
            section.cash_usd_micros,
            UsdMicros::from_usd(1_000.0).unwrap()
        );
        assert!(section.drawdown.is_none());
    }
}
