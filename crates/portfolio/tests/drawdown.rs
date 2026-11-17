//! Drawdown math on a fixture series — exercised as an integration
//! test against the public `portfolio::compute_drawdown` entry point,
//! not just `drawdown`'s own inline unit tests.

use chrono::{Duration, Utc};

use portfolio::{compute_drawdown, EquityPoint, PortfolioError};
use types::UsdMicros;

fn usd(v: f64) -> UsdMicros {
    UsdMicros::from_usd(v).unwrap()
}

fn series() -> Vec<EquityPoint> {
    let base = Utc::now();
    vec![
        EquityPoint {
            at: base,
            total_usd_micros: usd(1_000.0),
        },
        EquityPoint {
            at: base + Duration::hours(1),
            total_usd_micros: usd(1_500.0),
        },
        EquityPoint {
            at: base + Duration::hours(2),
            total_usd_micros: usd(1_200.0),
        },
        EquityPoint {
            at: base + Duration::hours(3),
            total_usd_micros: usd(900.0),
        },
        EquityPoint {
            at: base + Duration::hours(4),
            total_usd_micros: usd(1_100.0),
        },
    ]
}

#[test]
fn the_worst_peak_to_trough_is_from_the_1500_high_to_the_900_low() {
    let dd = compute_drawdown(&series()).unwrap();
    assert_eq!(dd.peak_usd_micros, usd(1_500.0));
    assert_eq!(dd.trough_usd_micros, usd(900.0));
    assert_eq!(dd.max_drawdown_usd_micros, usd(600.0));
    assert!((dd.max_drawdown_pct - 0.4).abs() < 1e-9);
}

#[test]
fn an_empty_fixture_reports_no_history_rather_than_a_fake_zero() {
    let result = compute_drawdown(&[]);
    assert!(matches!(result, Err(PortfolioError::NoHistory)));
}

#[test]
fn a_single_point_series_has_no_drawdown_at_all() {
    let point = EquityPoint {
        at: Utc::now(),
        total_usd_micros: usd(100.0),
    };
    let dd = compute_drawdown(&[point]).unwrap();
    assert_eq!(dd.max_drawdown_usd_micros, UsdMicros::ZERO);
    assert_eq!(dd.current_drawdown_pct, 0.0);
}
