//! Strategy attribution and promotion state — the one page backed by
//! `/v1/tools/get_strategies`, a new read-only route added to `api`
//! alongside this crate (see `crates/api/src/routes.rs` deviation 5
//! and `api_client::ApiClient::strategies`'s own doc comment).

use axum::extract::State;
use axum::response::Html;

use crate::error::DashboardError;
use crate::{components::kill_banner, escape, pages, AppState};

const WINDOW_DAYS: i64 = 30;

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let since = chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS);
    let result = state.api.strategies(since).await?;

    let body = match &result.state {
        Some(section) => {
            let attribution = render_attribution(&section.attribution);
            let changes = render_changes(&section.promotion_changes);
            format!(
                "<h1>Strategies</h1>\
                 <p class=\"hint\">Last {WINDOW_DAYS} days.</p>\
                 <h2>Attribution</h2>{attribution}\
                 <h2>Promotion changes</h2>{changes}"
            )
        }
        None => {
            pages::tool_result_error("Strategies", result.error.as_deref(), &result.explanation)
        }
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: strategies",
        &kill_html,
        &body,
    )))
}

fn render_attribution(rows: &[strategy::StrategyPnL]) -> String {
    if rows.is_empty() {
        return "<p class=\"empty\">No strategy attribution recorded yet.</p>".to_string();
    }
    let body: String = rows
        .iter()
        .map(|pnl| {
            format!(
                "<tr><td>{id}</td><td>{realized}</td><td>{trades}</td></tr>",
                id = escape(&pnl.strategy_id.to_string()),
                realized = escape(&pnl.realized_usd_micros.to_string()),
                trades = pnl.trade_count,
            )
        })
        .collect();
    format!(
        "<table class=\"attribution\"><thead><tr><th>Strategy</th><th>Realized</th>\
         <th>Trades</th></tr></thead><tbody>{body}</tbody></table>"
    )
}

fn render_changes(changes: &[report::PromotionChange]) -> String {
    if changes.is_empty() {
        return "<p class=\"empty\">No promotions or rollbacks recorded yet.</p>".to_string();
    }
    let items: String = changes
        .iter()
        .map(|change| match change {
            report::PromotionChange::Promoted(promotion) => format!(
                "<li><strong>Promoted</strong> slot {slot:?} &rarr; strategy {strategy} \
                 ({mode}) at {at}</li>",
                slot = promotion.slot,
                strategy = escape(&promotion.evidence.strategy_id.to_string()),
                mode = escape(&promotion.target_mode.to_string()),
                at = escape(&promotion.decided_at.to_rfc3339()),
            ),
            report::PromotionChange::RolledBack(rollback) => format!(
                "<li><strong>Rolled back</strong> slot {slot:?}: {from} &rarr; {to} &mdash; {reason} \
                 at {at}</li>",
                slot = rollback.slot,
                from = escape(&rollback.rolled_back_from.to_string()),
                to = rollback
                    .rolled_back_to
                    .map(|id| id.to_string())
                    .map(|s| escape(&s))
                    .unwrap_or_else(|| "none".to_string()),
                reason = escape(&rollback.reason),
                at = escape(&rollback.at.to_rfc3339()),
            ),
        })
        .collect();
    format!("<ul class=\"promotion-changes\">{items}</ul>")
}
