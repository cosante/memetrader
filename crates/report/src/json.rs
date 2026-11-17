//! Agent-facing JSON of the same numbers the owner's markdown report
//! shows — never a second, independently-computed figure.

use crate::error::ReportResult;
use crate::DailyReport;

/// Serializes `report` as pretty JSON, the exact structure
/// `data/reports/YYYY-MM-DD-pnl.json` holds.
pub fn render_json(report: &DailyReport) -> ReportResult<String> {
    Ok(serde_json::to_string_pretty(report)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lines::LineTotals, pnl::PnlSection, strategies::StrategiesSection};
    use chrono::Utc;
    use monetization::Line;

    #[test]
    fn json_round_trips_the_same_report() {
        let report = DailyReport {
            generated_at: Utc::now(),
            pnl: PnlSection {
                equity_usd_micros: types::UsdMicros(1),
                cash_usd_micros: types::UsdMicros(1),
                exposure: portfolio::Exposure {
                    by_venue: vec![],
                    by_mint: vec![],
                    total_gross_usd_micros: types::UsdMicros::ZERO,
                    total_net_usd_micros: types::UsdMicros::ZERO,
                },
                drawdown: None,
            },
            strategies: StrategiesSection {
                attribution: vec![],
                promotion_changes: vec![],
            },
            lines: vec![LineTotals {
                line: Line::TradingPnl,
                expected_usd_micros: types::UsdMicros::ZERO,
                booked_usd_micros: types::UsdMicros::ZERO,
                entry_count: 0,
            }],
        };

        let json = render_json(&report).unwrap();
        let decoded: DailyReport = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.pnl.equity_usd_micros, report.pnl.equity_usd_micros);
        assert_eq!(decoded.lines.len(), 1);
    }
}
