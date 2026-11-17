//! Peak-to-trough and daily drawdown over an equity time series.
//! Pure math over [`crate::equity::EquityPoint`]s the caller already
//! has — no I/O, no opinion on how the series was collected.

use chrono::{DateTime, Datelike, Utc};
use serde::{Deserialize, Serialize};

use types::UsdMicros;

use crate::equity::EquityPoint;
use crate::error::{PortfolioError, PortfolioResult};

/// The worst peak-to-trough decline seen across a series, plus where
/// the series currently stands relative to its own all-time peak.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Drawdown {
    pub peak_usd_micros: UsdMicros,
    pub peak_at: DateTime<Utc>,
    pub trough_usd_micros: UsdMicros,
    pub trough_at: DateTime<Utc>,
    /// `peak_usd_micros - trough_usd_micros` for the single worst
    /// peak-to-trough decline in the series (not necessarily the
    /// decline from the all-time peak to the series' last point).
    pub max_drawdown_usd_micros: UsdMicros,
    /// `max_drawdown_usd_micros / peak_usd_micros` for that same
    /// worst decline, as a fraction (0.25 == 25%). `0.0` when the
    /// peak itself was zero or negative (no meaningful percentage).
    pub max_drawdown_pct: f64,
    /// How far the series' *last* point sits below its all-time peak
    /// so far, as a fraction. `0.0` once a new all-time high is made.
    pub current_drawdown_pct: f64,
}

/// Computes [`Drawdown`] over `series`, which must be in chronological
/// order (callers build it that way; this function does not re-sort,
/// so an out-of-order series silently produces a meaningless result —
/// the same "garbage in, garbage out" contract every other pure
/// function in this crate keeps, no hidden re-sort that would mask a
/// caller bug).
pub fn compute_drawdown(series: &[EquityPoint]) -> PortfolioResult<Drawdown> {
    let first = series.first().ok_or(PortfolioError::NoHistory)?;

    let mut running_peak = *first;
    let mut worst_peak = *first;
    let mut worst_trough = *first;
    let mut worst_decline = UsdMicros::ZERO;

    for point in series {
        if point.total_usd_micros > running_peak.total_usd_micros {
            running_peak = *point;
        }
        let decline = (running_peak.total_usd_micros - point.total_usd_micros)
            .map_err(|_| PortfolioError::overflow("drawdown_decline"))?;
        if decline > worst_decline {
            worst_decline = decline;
            worst_peak = running_peak;
            worst_trough = *point;
        }
    }

    let max_drawdown_pct = if worst_peak.total_usd_micros.0 > 0 {
        worst_decline.as_usd() / worst_peak.total_usd_micros.as_usd()
    } else {
        0.0
    };

    let last = series.last().expect("series has at least `first`");
    let all_time_peak = series
        .iter()
        .max_by_key(|p| p.total_usd_micros)
        .expect("series is non-empty");
    let current_decline = (all_time_peak.total_usd_micros - last.total_usd_micros)
        .map_err(|_| PortfolioError::overflow("drawdown_current_decline"))?;
    let current_drawdown_pct = if all_time_peak.total_usd_micros.0 > 0 && current_decline.0 > 0 {
        current_decline.as_usd() / all_time_peak.total_usd_micros.as_usd()
    } else {
        0.0
    };

    Ok(Drawdown {
        peak_usd_micros: worst_peak.total_usd_micros,
        peak_at: worst_peak.at,
        trough_usd_micros: worst_trough.total_usd_micros,
        trough_at: worst_trough.at,
        max_drawdown_usd_micros: worst_decline,
        max_drawdown_pct,
        current_drawdown_pct,
    })
}

/// Drawdown restricted to points recorded on the same UTC calendar day
/// as `on`. Returns [`PortfolioError::NoHistory`] if the series has no
/// point on that day — a daily drawdown report should say "no data",
/// never silently reuse a different day's number.
pub fn daily_drawdown(series: &[EquityPoint], on: DateTime<Utc>) -> PortfolioResult<Drawdown> {
    let same_day: Vec<EquityPoint> = series
        .iter()
        .filter(|p| p.at.year() == on.year() && p.at.ordinal() == on.ordinal())
        .copied()
        .collect();
    compute_drawdown(&same_day)
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    fn point(base: DateTime<Utc>, hours: i64, total: f64) -> EquityPoint {
        EquityPoint {
            at: base + Duration::hours(hours),
            total_usd_micros: usd(total),
        }
    }

    #[test]
    fn a_rise_then_fall_reports_the_real_peak_to_trough() {
        let base = Utc::now();
        let series = vec![
            point(base, 0, 100.0),
            point(base, 1, 150.0), // peak
            point(base, 2, 90.0),  // trough: 150 -> 90 is a 60 decline
            point(base, 3, 120.0),
        ];
        let dd = compute_drawdown(&series).unwrap();
        assert_eq!(dd.peak_usd_micros, usd(150.0));
        assert_eq!(dd.trough_usd_micros, usd(90.0));
        assert_eq!(dd.max_drawdown_usd_micros, usd(60.0));
        assert!((dd.max_drawdown_pct - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_new_all_time_high_at_the_end_means_zero_current_drawdown() {
        let base = Utc::now();
        let series = vec![
            point(base, 0, 100.0),
            point(base, 1, 80.0),
            point(base, 2, 130.0), // new all-time high, and the last point
        ];
        let dd = compute_drawdown(&series).unwrap();
        assert_eq!(dd.current_drawdown_pct, 0.0);
    }

    #[test]
    fn being_below_the_all_time_peak_at_the_end_shows_a_nonzero_current_drawdown() {
        let base = Utc::now();
        let series = vec![
            point(base, 0, 100.0),
            point(base, 1, 200.0),
            point(base, 2, 150.0),
        ];
        let dd = compute_drawdown(&series).unwrap();
        assert!((dd.current_drawdown_pct - 0.25).abs() < 1e-9);
    }

    #[test]
    fn an_empty_series_is_no_history_not_a_panic() {
        let result = compute_drawdown(&[]);
        assert!(matches!(result, Err(PortfolioError::NoHistory)));
    }

    #[test]
    fn a_monotonically_rising_series_has_zero_drawdown() {
        let base = Utc::now();
        let series = vec![
            point(base, 0, 100.0),
            point(base, 1, 110.0),
            point(base, 2, 120.0),
        ];
        let dd = compute_drawdown(&series).unwrap();
        assert_eq!(dd.max_drawdown_usd_micros, UsdMicros::ZERO);
    }

    #[test]
    fn daily_drawdown_only_considers_points_from_the_requested_day() {
        let base = Utc::now();
        let today_series = vec![point(base, 0, 100.0), point(base, 2, 80.0)];
        let yesterday = point(base - Duration::days(1), 0, 9_999.0);
        let mut series = today_series.clone();
        series.push(yesterday);
        let dd = daily_drawdown(&series, base).unwrap();
        // The 9999 figure from yesterday must never leak into today's peak.
        assert_eq!(dd.peak_usd_micros, usd(100.0));
    }
}
