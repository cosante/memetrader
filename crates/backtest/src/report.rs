//! Sharpe-like stats, drawdown, trade count — computed only from
//! per-trade returns that have already had [`crate::CostModel`]
//! applied. No fantasy fills: a trade with no real tick on the other
//! side of it never contributes a return here.

use serde::{Deserialize, Serialize};

/// `sharpe_like` is the mean per-trade return divided by its sample
/// standard deviation (`0.0` on fewer than two trades or a flat
/// return series — there is no meaningful ratio to report).
/// `max_drawdown` is the worst peak-to-trough drop in the cumulative
/// equity curve built by compounding `trade_returns` in order,
/// expressed as a positive fraction (`0.0` means no drawdown at all).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacktestReport {
    pub trade_count: usize,
    pub total_return: f64,
    pub sharpe_like: f64,
    pub max_drawdown: f64,
}

impl BacktestReport {
    /// Builds a report from a sequence of already cost-adjusted
    /// per-trade returns, oldest first.
    pub fn from_trade_returns(trade_returns: &[f64]) -> Self {
        if trade_returns.is_empty() {
            return Self {
                trade_count: 0,
                total_return: 0.0,
                sharpe_like: 0.0,
                max_drawdown: 0.0,
            };
        }

        let mut equity: f64 = 1.0;
        let mut peak: f64 = 1.0;
        let mut max_drawdown = 0.0f64;
        for r in trade_returns {
            equity *= 1.0 + r;
            peak = peak.max(equity);
            let drawdown = (peak - equity) / peak;
            max_drawdown = max_drawdown.max(drawdown);
        }

        let n = trade_returns.len() as f64;
        let mean = trade_returns.iter().sum::<f64>() / n;
        let variance = trade_returns
            .iter()
            .map(|r| (r - mean).powi(2))
            .sum::<f64>()
            / n.max(2.0).max(1.0);
        let stddev = variance.sqrt();
        let sharpe_like = if trade_returns.len() >= 2 && stddev > 0.0 {
            mean / stddev
        } else {
            0.0
        };

        Self {
            trade_count: trade_returns.len(),
            total_return: equity - 1.0,
            sharpe_like,
            max_drawdown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_trades_is_a_flat_zero_report() {
        let report = BacktestReport::from_trade_returns(&[]);
        assert_eq!(report.trade_count, 0);
        assert_eq!(report.total_return, 0.0);
    }

    #[test]
    fn a_losing_streak_shows_a_negative_total_return() {
        let report = BacktestReport::from_trade_returns(&[-0.05, -0.05, -0.05]);
        assert!(report.total_return < 0.0);
        assert_eq!(report.trade_count, 3);
    }

    #[test]
    fn a_drawdown_is_measured_from_the_running_peak() {
        let report = BacktestReport::from_trade_returns(&[0.10, -0.05, -0.05]);
        assert!(report.max_drawdown > 0.0);
    }
}
