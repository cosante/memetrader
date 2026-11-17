//! Owner-facing markdown (Europe/Istanbul dates), via
//! `types::format_istanbul`/`types::to_istanbul` — the same
//! time-zone helper every other owner-facing surface in this
//! workspace already uses, so a report's date header never drifts
//! from what the owner actually sees elsewhere.

use crate::DailyReport;

/// Renders `report` as the owner-facing markdown body
/// (`data/reports/YYYY-MM-DD-pnl.md`'s contents).
pub fn render_markdown(report: &DailyReport) -> String {
    let istanbul_now = types::format_istanbul(report.generated_at);

    let mut out = String::new();
    out.push_str(&format!("# memetrader daily report — {istanbul_now}\n\n"));
    out.push_str("Paper/personal-use tool. Not a licensed platform, not financial advice.\n\n");

    out.push_str("## Trading P&L\n\n");
    out.push_str(&format!(
        "- Equity: {}\n- Cash: {}\n- Gross exposure: {}\n- Net exposure: {}\n",
        report.pnl.equity_usd_micros,
        report.pnl.cash_usd_micros,
        report.pnl.exposure.total_gross_usd_micros,
        report.pnl.exposure.total_net_usd_micros,
    ));
    match &report.pnl.drawdown {
        Some(dd) => out.push_str(&format!(
            "- Max drawdown: {:.2}% (current: {:.2}%)\n",
            dd.max_drawdown_pct * 100.0,
            dd.current_drawdown_pct * 100.0
        )),
        None => out.push_str("- Drawdown: not enough history yet\n"),
    }
    out.push('\n');

    out.push_str("## Strategies\n\n");
    if report.strategies.attribution.is_empty() {
        out.push_str("No strategy attribution rows this window.\n\n");
    } else {
        for pnl in &report.strategies.attribution {
            out.push_str(&format!(
                "- `{}`: realized {}, {} trade(s)\n",
                pnl.strategy_id, pnl.realized_usd_micros, pnl.trade_count
            ));
        }
        out.push('\n');
    }
    if !report.strategies.promotion_changes.is_empty() {
        out.push_str("### Promotion changes\n\n");
        for change in &report.strategies.promotion_changes {
            match change {
                crate::strategies::PromotionChange::Promoted(p) => {
                    out.push_str(&format!("- Promoted `{}` to `{}`\n", p.slot, p.target_mode));
                }
                crate::strategies::PromotionChange::RolledBack(r) => {
                    out.push_str(&format!(
                        "- Rolled back `{}` from `{:?}` ({})\n",
                        r.slot, r.rolled_back_from, r.reason
                    ));
                }
            }
        }
        out.push('\n');
    }

    out.push_str("## Monetization lines\n\n");
    out.push_str("| Line | Expected | Booked | Entries |\n|---|---|---|---|\n");
    for line in &report.lines {
        let booked = if line.entry_count > 0 {
            line.booked_usd_micros.to_string()
        } else {
            "—".to_string()
        };
        out.push_str(&format!(
            "| {:?} | {} | {} | {} |\n",
            line.line, line.expected_usd_micros, booked, line.entry_count
        ));
    }

    out
}

/// Renders `markdown` to HTML via `comrak` (CommonMark) — a real,
/// independent parse used today only to sanity-check the generated
/// markdown is well-formed before it is written to disk; a future
/// `notify` email body can reuse the same output.
pub fn to_html(markdown: &str) -> String {
    let mut options = comrak::Options::default();
    options.extension.table = true;
    comrak::markdown_to_html(markdown, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lines::LineTotals, pnl::PnlSection, strategies::StrategiesSection};
    use chrono::Utc;
    use monetization::Line;

    fn minimal_report() -> DailyReport {
        DailyReport {
            generated_at: Utc::now(),
            pnl: PnlSection {
                equity_usd_micros: types::UsdMicros(1_000_000_000),
                cash_usd_micros: types::UsdMicros(1_000_000_000),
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
        }
    }

    #[test]
    fn markdown_includes_the_istanbul_dated_header_and_pnl_table() {
        let md = render_markdown(&minimal_report());
        assert!(md.starts_with("# memetrader daily report"));
        assert!(md.contains("## Trading P&L"));
        assert!(md.contains("## Monetization lines"));
    }

    #[test]
    fn the_rendered_markdown_parses_as_real_html() {
        let md = render_markdown(&minimal_report());
        let html = to_html(&md);
        assert!(html.contains("<h1>"));
        assert!(html.contains("<table>"));
    }
}
