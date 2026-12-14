//! App router: the full HTTP surface for this crate's binary
//! (`memetrader-dashboard`). Every route here is a `GET` — see
//! `tests/read_only.rs` for the test that enforces that structurally,
//! not just by review. Pages render server-side HTML (no WASM
//! frontend, no JS build step) from data fetched off a running
//! `memetrader-api` via [`api_client`]; `assets/app.css` is embedded
//! into the binary at compile time, so this process has no runtime
//! dependency on a working directory containing `assets/`.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-40-apps-dashboard.md` and
//! `plans/ss-2026-11-15/file-tree/tree-apps-dashboard.md` for the full
//! spec this crate implements.
//!
//! **Not the operator interface** — agents use the MCP (`mcp_server`)
//! or HTTP (`api`) tool surfaces; this exists only so the owner can
//! glance at P&L/kill state without a terminal, per `README.md`.
//! **No mutate route is registered anywhere in this crate** — every
//! handler below only ever calls a `GET` route on `memetrader-api`
//! (itself read-only for every path this crate calls) or reads the
//! on-disk kill-switch file directly (see `state.rs`).

#![forbid(unsafe_code)]

pub mod api_client;
pub mod auth;
pub mod error;
pub mod pages;
pub mod state;

pub mod components {
    pub mod explain;
    pub mod kill_banner;
    pub mod pnl_chart;
}

use axum::http::header::{HeaderName, CONTENT_TYPE};
use axum::routing::get;
use axum::Router;

pub use state::AppState;

/// Builds the full router: one `GET` page per `pages::*` module, plus
/// `/app.css`. [`auth::require_loopback_peer`] is layered on by
/// `main.rs`, not here, since it needs `ConnectInfo` wired in by the
/// server rather than the router itself.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(pages::overview::show))
        .route("/positions", get(pages::positions::show))
        .route("/strategies", get(pages::strategies::show))
        .route("/alerts", get(pages::alerts::show))
        .route("/alpha", get(pages::alpha::show))
        .route("/ledger", get(pages::ledger::show))
        .route("/audit", get(pages::audit::show))
        .route("/policy", get(pages::policy::show))
        .route("/app.css", get(app_css))
        .with_state(state)
}

async fn app_css() -> ([(HeaderName, &'static str); 1], &'static str) {
    (
        [(CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../assets/app.css"),
    )
}

/// Minimal HTML-escaping for the handful of owner-controlled strings
/// (free-text kill-switch notes, strategy/slot names, ...) this crate
/// ever interpolates into a page. Not a general-purpose sanitizer —
/// there is no user-generated HTML anywhere on this read-only
/// dashboard, only plain-string fields already typed that way
/// upstream.
pub(crate) fn escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_neutralizes_the_four_html_metacharacters() {
        assert_eq!(
            escape("<b>a & \"b\"</b>"),
            "&lt;b&gt;a &amp; &quot;b&quot;&lt;/b&gt;"
        );
    }

    #[test]
    fn escape_leaves_plain_text_untouched() {
        assert_eq!(escape("momentum_threshold"), "momentum_threshold");
    }
}
