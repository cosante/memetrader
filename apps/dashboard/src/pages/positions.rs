//! Open positions and marks. `GET /v1/tools/get_positions` returns a
//! bare array (never a `types::ToolResult` envelope — see
//! `crates/api/src/routes.rs::get_positions`), so this page has no
//! error-vs-empty ambiguity to render: an empty list is just "no open
//! positions right now".

use axum::extract::State;
use axum::response::Html;

use crate::components::kill_banner;
use crate::error::DashboardError;
use crate::{escape, pages, AppState};

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let open = state.api.positions().await?;

    let body = if open.is_empty() {
        "<h1>Positions</h1><p class=\"empty\">No open positions.</p>".to_string()
    } else {
        let rows: String = open.iter().map(render_row).collect();
        format!(
            "<h1>Positions</h1><table class=\"positions\">\
             <thead><tr><th>Venue</th><th>Mint/Symbol</th><th>Side</th><th>Size</th>\
             <th>Avg entry</th><th>Last mark</th><th>Realized</th><th>Fees</th></tr></thead>\
             <tbody>{rows}</tbody></table>"
        )
    };

    Ok(Html(pages::layout(
        "memetrader-dashboard: positions",
        &kill_html,
        &body,
    )))
}

fn render_row(managed: &positions::ManagedPosition) -> String {
    let position = &managed.position;
    let identity = position
        .mint
        .as_ref()
        .map(|m| m.to_string())
        .or_else(|| position.symbol.clone())
        .unwrap_or_else(|| "-".to_string());
    let last_mark = managed
        .last_mark
        .as_ref()
        .map(|m| m.price_usd_micros.to_string())
        .unwrap_or_else(|| "no mark yet".to_string());
    format!(
        "<tr><td>{venue}</td><td>{identity}</td><td>{side}</td><td>{size}</td>\
         <td>{entry}</td><td>{mark}</td><td>{realized}</td><td>{fees}</td></tr>",
        venue = escape(&position.venue.to_string()),
        identity = escape(&identity),
        side = escape(&position.side.to_string()),
        size = position.size_token_amount,
        entry = escape(&position.avg_entry_price_usd_micros.to_string()),
        mark = escape(&last_mark),
        realized = escape(&managed.realized_usd_micros.to_string()),
        fees = escape(&managed.fees_usd_micros.to_string()),
    )
}
