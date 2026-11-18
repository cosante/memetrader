//! Monetization ledger: every revenue line's expected/booked totals
//! for the window, including lines that are off (see
//! `report::lines::build_lines_section`'s own doc comment — "never
//! omitted", so this page never filters a disabled line out either).

use axum::extract::State;
use axum::response::Html;

use crate::components::kill_banner;
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

const WINDOW_DAYS: i64 = 30;

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let since = chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS);
    let result = state.api.ledger(since).await?;

    let body = match &result.state {
        Some(lines) => {
            let rows: String = lines.iter().map(render_row).collect();
            format!(
                "<h1>Ledger</h1><p class=\"hint\">Last {WINDOW_DAYS} days, every line shown \
                 including those currently off.</p>\
                 <table class=\"ledger\"><thead><tr><th>Line</th><th>Expected</th>\
                 <th>Booked</th><th>Entries</th></tr></thead><tbody>{rows}</tbody></table>"
            )
        }
        None => pages::tool_result_error("Ledger", result.error.as_deref(), &result.explanation),
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: ledger",
        &kill_html,
        &body,
    )))
}

fn render_row(totals: &report::LineTotals) -> String {
    format!(
        "<tr><td>{line:?}</td><td>{expected}</td><td>{booked}</td><td>{count}</td></tr>",
        line = totals.line,
        expected = escape(&totals.expected_usd_micros.to_string()),
        booked = escape(&totals.booked_usd_micros.to_string()),
        count = totals.entry_count,
    )
}
