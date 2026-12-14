//! Page modules, plus the one shared HTML shell every page renders
//! into: nav, kill banner, and the page's own body. No page module
//! here ever registers anything but a `GET` handler — see
//! `tests/read_only.rs`.

pub mod alerts;
pub mod alpha;
pub mod audit;
pub mod ledger;
pub mod overview;
pub mod policy;
pub mod positions;
pub mod strategies;

/// Wraps `body_html` in the one page shell every route uses.
/// `kill_banner_html` is spliced in verbatim (already escaped by
/// `components::kill_banner::render`) so it is the very first thing on
/// the page, before the nav — unmissable, per this crate's own
/// `README.md`.
pub fn layout(title: &str, kill_banner_html: &str, body_html: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\" />\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\
         <title>{title}</title><link rel=\"stylesheet\" href=\"/app.css\" /></head><body>\
         {kill_banner_html}\
         <nav class=\"nav\">{}</nav>\
         <main>{body_html}</main>\
         </body></html>",
        nav_links()
    )
}

/// `memetrader-api`'s `/v1/tools/get_*` routes answer `200` even when
/// the underlying tool call itself failed (a `types::ToolResult` with
/// `state: None`, `error: Some(..)`) — a real business-logic refusal,
/// not a transport failure, so [`crate::error::DashboardError`] is the
/// wrong shape for it. Every page that calls one of those routes
/// renders this block instead of unwrapping `state` when it is
/// `None`.
pub fn tool_result_error(
    label: &str,
    error: Option<&str>,
    explanation: &types::Explanation,
) -> String {
    format!(
        "<h1>{label}</h1><p class=\"error\">{}</p>{}",
        crate::escape(error.unwrap_or("memetrader-api returned no state and no error")),
        crate::components::explain::render(explanation)
    )
}

fn nav_links() -> String {
    [
        ("/", "Overview"),
        ("/positions", "Positions"),
        ("/strategies", "Strategies"),
        ("/alerts", "Alerts"),
        ("/alpha", "Alpha"),
        ("/ledger", "Ledger"),
        ("/audit", "Audit"),
        ("/policy", "Policy"),
    ]
    .iter()
    .map(|(href, label)| format!("<a href=\"{href}\">{label}</a>"))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_puts_the_kill_banner_before_the_nav() {
        let html = layout("t", "<div class=\"kill-banner\">X</div>", "<p>body</p>");
        let banner_at = html.find("kill-banner").unwrap();
        let nav_at = html.find("class=\"nav\"").unwrap();
        assert!(banner_at < nav_at);
    }

    #[test]
    fn layout_links_every_page() {
        let html = layout("t", "", "body");
        for href in [
            "/",
            "/positions",
            "/strategies",
            "/alerts",
            "/alpha",
            "/ledger",
            "/audit",
            "/policy",
        ] {
            assert!(
                html.contains(&format!("href=\"{href}\"")),
                "missing nav link to {href}"
            );
        }
    }
}
