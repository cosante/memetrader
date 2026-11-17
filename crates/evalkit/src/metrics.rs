//! Turns a [`crate::replay::BacktestReport`] into the leaderboard's
//! scoring columns: net P&L, max drawdown, win rate, a Sharpe-like ratio,
//! and trade count. No fantasy numbers — every figure here is computed
//! straight off the same equity curve and fill history the paper engine
//! actually produced.

use types::UsdMicros;

use crate::replay::BacktestReport;

/// One strategy's scored result, ready to rank and persist.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StrategyScore {
    pub strategy_name: String,
    pub pnl_usd: f64,
    pub pnl_pct: f64,
    pub max_drawdown_usd: f64,
    pub max_drawdown_pct: f64,
    pub win_rate: f64,
    /// Mean per-tick equity return divided by its standard deviation —
    /// "Sharpe-like" because it is not annualized against a risk-free
    /// rate and uses tick-over-tick returns, not daily returns. Useful
    /// only to rank strategies against each other on the same tick
    /// cadence, never as a real portfolio Sharpe ratio.
    pub sharpe_like: f64,
    pub trade_count: u64,
    pub ticks_processed: u64,
}

/// Scores one backtest report. Never panics on an empty/flat equity
/// curve or zero trades — those just produce `0.0`/`NaN`-free defaults
/// rather than crashing a leaderboard run partway through.
pub fn score(report: &BacktestReport) -> StrategyScore {
    let pnl_usd = net_pnl_usd(report);
    let pnl_pct = if report.starting_cash_usd > 0.0 {
        pnl_usd / report.starting_cash_usd * 100.0
    } else {
        0.0
    };
    let (max_drawdown_usd, max_drawdown_pct) = max_drawdown(&report.equity_curve);
    let win_rate = win_rate(&report.realized_trades_usd_micros);
    let sharpe_like = sharpe_like_ratio(&report.equity_curve);

    StrategyScore {
        strategy_name: report.strategy_name.clone(),
        pnl_usd,
        pnl_pct,
        max_drawdown_usd,
        max_drawdown_pct,
        win_rate,
        sharpe_like,
        trade_count: report.trade_count,
        ticks_processed: report.ticks_processed,
    }
}

/// Net P&L after every itemized cost (fees, tips, failed-tx cost) — the
/// same `net_usd_micros` accounting `types::PnlSnapshot` defines, read
/// back out as plain USD for the leaderboard.
fn net_pnl_usd(report: &BacktestReport) -> f64 {
    report
        .pnl
        .net_usd_micros()
        .map(UsdMicros::as_usd)
        .unwrap_or_else(|_| report.ending_equity_usd - report.starting_cash_usd)
}

/// Largest peak-to-trough decline in the equity curve, both in absolute
/// USD and as a percentage of the peak at the time of that peak.
fn max_drawdown(equity_curve: &[(chrono::DateTime<chrono::Utc>, f64)]) -> (f64, f64) {
    let mut peak = f64::MIN;
    let mut max_dd_usd = 0.0_f64;
    let mut max_dd_pct = 0.0_f64;
    for &(_, equity) in equity_curve {
        if equity > peak {
            peak = equity;
        }
        if peak > 0.0 {
            let dd_usd = peak - equity;
            let dd_pct = dd_usd / peak * 100.0;
            if dd_usd > max_dd_usd {
                max_dd_usd = dd_usd;
            }
            if dd_pct > max_dd_pct {
                max_dd_pct = dd_pct;
            }
        }
    }
    (max_dd_usd, max_dd_pct)
}

/// Fraction of closed (sell) trades with positive net-of-cost realized
/// P&L. `0.0` (not `NaN`) when there were no trades at all.
fn win_rate(realized_trades_usd_micros: &[UsdMicros]) -> f64 {
    if realized_trades_usd_micros.is_empty() {
        return 0.0;
    }
    let wins = realized_trades_usd_micros
        .iter()
        .filter(|t| t.0 > 0)
        .count();
    wins as f64 / realized_trades_usd_micros.len() as f64
}

/// Mean tick-over-tick equity return divided by its population standard
/// deviation. `0.0` when there are fewer than two equity points or the
/// return series has zero variance (e.g. a strategy that never trades).
fn sharpe_like_ratio(equity_curve: &[(chrono::DateTime<chrono::Utc>, f64)]) -> f64 {
    if equity_curve.len() < 2 {
        return 0.0;
    }
    let returns: Vec<f64> = equity_curve
        .windows(2)
        .filter_map(|w| {
            let (_, prev) = w[0];
            let (_, next) = w[1];
            if prev != 0.0 {
                Some((next - prev) / prev)
            } else {
                None
            }
        })
        .collect();
    if returns.len() < 2 {
        return 0.0;
    }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / returns.len() as f64;
    let stdev = variance.sqrt();
    if stdev == 0.0 {
        0.0
    } else {
        mean / stdev
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn report_with_equity_curve(curve: Vec<f64>, trades: Vec<i64>) -> BacktestReport {
        let base = Utc::now();
        let equity_curve = curve
            .into_iter()
            .enumerate()
            .map(|(i, v)| (base + chrono::Duration::seconds(i as i64), v))
            .collect();
        BacktestReport {
            strategy_name: "test".into(),
            starting_cash_usd: 100.0,
            ticks_processed: 10,
            ending_equity_usd: 100.0,
            pnl: types::PnlSnapshot {
                as_of: base,
                strategy_id: None,
                realized_usd_micros: UsdMicros::ZERO,
                unrealized_usd_micros: UsdMicros::ZERO,
                fees_usd_micros: UsdMicros::ZERO,
                tips_usd_micros: UsdMicros::ZERO,
                failed_tx_cost_usd_micros: UsdMicros::ZERO,
                fill_count: trades.len() as u64,
            },
            equity_curve,
            trade_count: trades.len() as u64,
            realized_trades_usd_micros: trades.into_iter().map(UsdMicros).collect(),
        }
    }

    #[test]
    fn max_drawdown_finds_the_worst_peak_to_trough_move() {
        let report = report_with_equity_curve(vec![100.0, 120.0, 90.0, 110.0, 80.0], vec![]);
        let (dd_usd, dd_pct) = max_drawdown(&report.equity_curve);
        // Worst drop is peak 120 -> 80 = 40, i.e. 33.33%.
        assert!((dd_usd - 40.0).abs() < 1e-9);
        assert!((dd_pct - 33.333_333).abs() < 1e-3);
    }

    #[test]
    fn win_rate_counts_positive_net_trades_only() {
        let report = report_with_equity_curve(vec![100.0, 100.0], vec![10, -5, 3, 0]);
        let wr = win_rate(&report.realized_trades_usd_micros);
        // Two positive (10, 3) out of four => 0.5.
        assert!((wr - 0.5).abs() < 1e-9);
    }

    #[test]
    fn win_rate_is_zero_not_nan_with_no_trades() {
        assert_eq!(win_rate(&[]), 0.0);
    }

    #[test]
    fn sharpe_like_is_zero_for_a_flat_equity_curve() {
        let report = report_with_equity_curve(vec![100.0; 10], vec![]);
        assert_eq!(sharpe_like_ratio(&report.equity_curve), 0.0);
    }

    #[test]
    fn sharpe_like_is_positive_for_a_steadily_rising_curve() {
        let curve: Vec<f64> = (0..20).map(|i| 100.0 + i as f64).collect();
        let report = report_with_equity_curve(curve, vec![]);
        assert!(sharpe_like_ratio(&report.equity_curve) > 0.0);
    }

    #[test]
    fn score_reports_a_finite_number_even_with_no_trades() {
        let report = report_with_equity_curve(vec![100.0, 100.0, 100.0], vec![]);
        let score = score(&report);
        assert_eq!(score.trade_count, 0);
        assert!(score.pnl_usd.is_finite());
        assert!(score.sharpe_like.is_finite());
    }
}
