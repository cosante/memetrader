//! Public policy view — read-only, deliberately with no editor: the
//! owner edits `POLICY.toml`/`POLICY.md` directly (per FP-40's own
//! task spec), this page only ever shows
//! `types::PublicPolicyView`, the one secret-free view
//! `policy::public_view::to_public_view` already produces (see
//! `crates/api/src/routes.rs::get_policy_public` — never wrapped in a
//! `types::ToolResult`, so there is no "ok:false" case here, only a
//! transport failure, which `DashboardError` already covers).

use axum::extract::State;
use axum::response::Html;

use crate::components::kill_banner;
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let view = state.api.policy().await?;

    let public_lines = if view.public_facing_lines_enabled.is_empty() {
        "<li class=\"empty\">none enabled</li>".to_string()
    } else {
        view.public_facing_lines_enabled
            .iter()
            .map(|line| format!("<li>{}</li>", escape(line)))
            .collect()
    };

    let body = format!(
        "<h1>Policy</h1><p class=\"hint\">Read-only. Edit <code>POLICY.toml</code>/\
         <code>POLICY.md</code> directly to change anything here.</p>\
         <dl class=\"stats\">\
           <dt>Mode</dt><dd>{mode}</dd>\
           <dt>Kill switch</dt><dd>{kill}</dd>\
           <dt>Max per trade</dt><dd>{per_trade}</dd>\
           <dt>Max daily loss</dt><dd>{daily_loss}</dd>\
           <dt>Max open positions</dt><dd>{max_positions}</dd>\
           <dt>Max launches/day</dt><dd>{max_launches}</dd>\
         </dl>\
         <h2>Public-facing lines enabled</h2><ul class=\"public-lines\">{public_lines}</ul>",
        mode = escape(&view.mode.to_string()),
        kill = if view.kill_switch_engaged {
            "engaged"
        } else {
            "clear"
        },
        per_trade = escape(&view.max_lamports_per_trade.to_string()),
        daily_loss = escape(&view.max_daily_loss_lamports.to_string()),
        max_positions = view.max_open_positions,
        max_launches = view.max_launches_per_day,
    );

    Ok(Html(pages::layout(
        "memetrader-dashboard: policy",
        &kill_html,
        &body,
    )))
}
