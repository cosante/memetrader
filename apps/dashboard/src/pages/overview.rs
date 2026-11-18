//! Overview page: equity, exposure, drawdown and the P&L sparkline —
//! plus the kill banner every page shows first.

use axum::extract::State;
use axum::response::Html;

use crate::components::{kill_banner, pnl_chart};
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let pnl = state.api.pnl().await?;

    let body = match &pnl.state {
        Some(section) => {
            let since = chrono::Utc::now() - chrono::Duration::days(30);
            let audit = state.api.audit_tail(since, 500).await?;
            let chart = match &audit.state {
                Some(rows) => pnl_chart::render(rows),
                None => pages::tool_result_error(
                    "chart unavailable",
                    audit.error.as_deref(),
                    &audit.explanation,
                ),
            };
            let drawdown = section
                .drawdown
                .map(|d| {
                    format!(
                        "{} ({:.1}% of peak)",
                        d.max_drawdown_usd_micros,
                        d.max_drawdown_pct * 100.0
                    )
                })
                .unwrap_or_else(|| "not enough history yet".to_string());
            format!(
                "<h1>Overview</h1>\
                 <dl class=\"stats\">\
                   <dt>Cash</dt><dd>{cash}</dd>\
                   <dt>Gross exposure</dt><dd>{gross}</dd>\
                   <dt>Net exposure</dt><dd>{net}</dd>\
                   <dt>Max drawdown</dt><dd>{dd}</dd>\
                 </dl>\
                 {chart}",
                cash = escape(&section.cash_usd_micros.to_string()),
                gross = escape(&section.exposure.total_gross_usd_micros.to_string()),
                net = escape(&section.exposure.total_net_usd_micros.to_string()),
                dd = escape(&drawdown),
            )
        }
        None => pages::tool_result_error("Overview", pnl.error.as_deref(), &pnl.explanation),
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: overview",
        &kill_html,
        &body,
    )))
}
