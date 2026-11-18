//! Simple P&L chart from portfolio snapshots. Reads the exact
//! `storage::ReportRow`s `portfolio::snapshot` already writes
//! (`kind == portfolio::snapshot::REPORT_KIND`) off the same
//! `get_audit_tail` rows `pages::overview`/`pages::audit` already
//! fetch — this component never computes a snapshot itself, only
//! plots ones `portfolio`/`report` already produced, and never opens
//! `storage::Db` to get them (see `Cargo.toml`'s comment on the
//! `portfolio` dependency).

use chrono::{DateTime, Utc};

use crate::escape;

struct Point {
    at: DateTime<Utc>,
    equity_usd: f64,
}

fn points_from(rows: &[storage::ReportRow]) -> Vec<Point> {
    let mut points: Vec<Point> = rows
        .iter()
        .filter(|row| row.kind == portfolio::snapshot::REPORT_KIND)
        .filter_map(|row| {
            let snapshot: portfolio::snapshot::Snapshot =
                serde_json::from_str(&row.summary).ok()?;
            Some(Point {
                at: snapshot.generated_at,
                equity_usd: snapshot.equity.cash_usd_micros.as_usd()
                    + snapshot.equity.positions_net_usd_micros.as_usd(),
            })
        })
        .collect();
    points.sort_by_key(|p| p.at);
    points
}

/// Renders an inline SVG sparkline, oldest to newest. A plain note
/// instead of a degenerate chart when fewer than two snapshots exist —
/// never a fake flat line.
pub fn render(rows: &[storage::ReportRow]) -> String {
    let points = points_from(rows);
    if points.len() < 2 {
        return "<p class=\"empty\">Not enough portfolio snapshots yet to chart.</p>".to_string();
    }

    const WIDTH: f64 = 480.0;
    const HEIGHT: f64 = 120.0;

    let min = points
        .iter()
        .map(|p| p.equity_usd)
        .fold(f64::INFINITY, f64::min);
    let max = points
        .iter()
        .map(|p| p.equity_usd)
        .fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(0.01);
    let step = WIDTH / (points.len() as f64 - 1.0);

    let path = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let x = i as f64 * step;
            let y = HEIGHT - ((p.equity_usd - min) / span) * HEIGHT;
            format!("{x:.1},{y:.1}")
        })
        .collect::<Vec<_>>()
        .join(" ");

    let first = points.first().expect("checked len >= 2 above");
    let last = points.last().expect("checked len >= 2 above");
    format!(
        "<svg class=\"pnl-chart\" viewBox=\"0 0 {WIDTH} {HEIGHT}\" preserveAspectRatio=\"none\" \
         role=\"img\" aria-label=\"Equity from {first_at} to {last_at}, {first_v:.2} to {last_v:.2} USD\">\
         <polyline points=\"{path}\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" />\
         </svg><p class=\"chart-caption\">{n} snapshots &middot; {first_v:.2} &rarr; {last_v:.2} USD</p>",
        first_at = escape(&first.at.to_rfc3339()),
        last_at = escape(&last.at.to_rfc3339()),
        first_v = first.equity_usd,
        last_v = last.equity_usd,
        n = points.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot_row(id: &str, generated_at: DateTime<Utc>, equity_usd: f64) -> storage::ReportRow {
        let snapshot = portfolio::Snapshot::new(
            portfolio::Equity {
                cash_usd_micros: types::UsdMicros::from_usd(equity_usd).unwrap(),
                positions_net_usd_micros: types::UsdMicros::ZERO,
                computed_at: generated_at,
            },
            portfolio::Exposure {
                by_venue: Vec::new(),
                by_mint: Vec::new(),
                total_gross_usd_micros: types::UsdMicros::ZERO,
                total_net_usd_micros: types::UsdMicros::ZERO,
            },
            None,
            generated_at,
        );
        storage::ReportRow {
            id: id.to_string(),
            kind: portfolio::snapshot::REPORT_KIND.to_string(),
            generated_at,
            summary: serde_json::to_string(&snapshot).unwrap(),
            value_usd_micros: 0,
        }
    }

    #[test]
    fn fewer_than_two_points_renders_a_note_not_a_chart() {
        let rows = vec![snapshot_row("a", Utc::now(), 100.0)];
        let html = render(&rows);
        assert!(html.contains("Not enough"));
        assert!(!html.contains("<svg"));
    }

    #[test]
    fn two_or_more_points_renders_a_real_polyline() {
        let t0 = Utc::now() - chrono::Duration::hours(2);
        let t1 = Utc::now() - chrono::Duration::hours(1);
        let rows = vec![snapshot_row("a", t0, 100.0), snapshot_row("b", t1, 142.5)];
        let html = render(&rows);
        assert!(html.contains("<svg"));
        assert!(html.contains("polyline"));
        assert!(html.contains("142.50"));
    }

    #[test]
    fn a_row_of_an_unrelated_kind_is_ignored() {
        let rows = vec![storage::ReportRow {
            id: "x".to_string(),
            kind: "strategy_attribution".to_string(),
            generated_at: Utc::now(),
            summary: "not a snapshot".to_string(),
            value_usd_micros: 0,
        }];
        assert_eq!(points_from(&rows).len(), 0);
    }
}
