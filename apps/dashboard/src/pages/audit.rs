//! Redacted audit tail: the most recent report rows of any kind
//! (promotions, rollbacks, strategy attribution, portfolio snapshots,
//! social drafts, ...), with every row's `summary` text run through
//! `logredact::PatternSet::builtin()` before it ever reaches HTML —
//! belt and suspenders on top of every report writer already only
//! ever serializing typed, secret-free structs into that field.

use axum::extract::State;
use axum::response::Html;
use logredact::Redactor;

use crate::components::kill_banner;
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

const WINDOW_DAYS: i64 = 7;
const LIMIT: usize = 200;

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let since = chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS);
    let result = state.api.audit_tail(since, LIMIT).await?;

    let body = match &result.state {
        Some(rows) if rows.is_empty() => format!(
            "<h1>Audit</h1><p class=\"hint\">Last {WINDOW_DAYS} days, up to {LIMIT} rows.</p>\
             <p class=\"empty\">No report rows yet.</p>"
        ),
        Some(rows) => {
            let body_rows: String = rows.iter().rev().map(render_row).collect();
            format!(
                "<h1>Audit</h1><p class=\"hint\">Last {WINDOW_DAYS} days, up to {LIMIT} rows, \
                 newest first. Every summary below is redacted.</p>\
                 <table class=\"audit\"><thead><tr><th>When</th><th>Kind</th>\
                 <th>Summary</th><th>Value</th></tr></thead><tbody>{body_rows}</tbody></table>"
            )
        }
        None => pages::tool_result_error("Audit", result.error.as_deref(), &result.explanation),
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: audit",
        &kill_html,
        &body,
    )))
}

fn render_row(row: &storage::ReportRow) -> String {
    let redacted_summary = logredact::PatternSet::builtin().redact(&row.summary);
    format!(
        "<tr><td>{at}</td><td>{kind}</td><td>{summary}</td><td>{value}</td></tr>",
        at = escape(&row.generated_at.to_rfc3339()),
        kind = escape(&row.kind),
        summary = escape(&redacted_summary),
        value = row.value_usd_micros,
    )
}
