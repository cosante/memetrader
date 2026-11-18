//! Research candidates and gates. `alpha::publish` already refuses any
//! candidate below its caller-supplied `ic_floor` (see that function's
//! own doc comment) — every row this page lists already cleared its
//! gate at publish time; there is no separately stored "gate value" on
//! a published `alpha::AlphaCandidate` to show per row.

use axum::extract::State;
use axum::response::Html;

use crate::components::kill_banner;
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

const WINDOW_DAYS: i64 = 30;

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let since = chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS);
    let result = state.api.alphas(since).await?;

    let body = match &result.state {
        Some(candidates) if candidates.is_empty() => format!(
            "<h1>Alpha</h1><p class=\"hint\">Last {WINDOW_DAYS} days.</p>\
             <p class=\"empty\">No published alpha candidates yet.</p>"
        ),
        Some(candidates) => {
            let rows: String = candidates.iter().map(render_row).collect();
            format!(
                "<h1>Alpha</h1><p class=\"hint\">Last {WINDOW_DAYS} days. Every row already \
                 cleared its publish-time IC gate.</p>\
                 <table class=\"alpha\"><thead><tr><th>Name</th><th>Feature set</th>\
                 <th>IC</th><th>Mean walk-forward IC</th><th>n</th><th>Published</th></tr>\
                 </thead><tbody>{rows}</tbody></table>"
            )
        }
        None => pages::tool_result_error("Alpha", result.error.as_deref(), &result.explanation),
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: alpha",
        &kill_html,
        &body,
    )))
}

fn render_row(candidate: &alpha::AlphaCandidate) -> String {
    format!(
        "<tr><td>{name}</td><td>{features}</td><td>{ic:.4}</td><td>{mean_ic:.4}</td>\
         <td>{n}</td><td>{published}</td></tr>",
        name = escape(&candidate.name),
        features = escape(&candidate.feature_set_name),
        ic = candidate.ic_report.ic,
        mean_ic = candidate.ic_report.mean_walk_forward_ic,
        n = candidate.ic_report.n,
        published = escape(&candidate.published_at.to_rfc3339()),
    )
}
