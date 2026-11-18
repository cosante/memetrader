//! UI error type. Every page handler in `pages/*` returns
//! `Result<Html<String>, DashboardError>` — a failure renders a plain
//! error page instead of panicking the server, and never leaks a
//! backend detail an owner-only page should not show (the upstream
//! `memetrader-api` error string is folded into a short label, not
//! echoed verbatim into HTML).

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

#[derive(Debug, thiserror::Error)]
pub enum DashboardError {
    /// `memetrader-api` did not respond, or responded with a non-2xx
    /// status (including 401 — a missing/wrong `MEMETRADER_API_TOKEN`).
    #[error("memetrader-api unavailable: {0}")]
    ApiUnavailable(String),
    /// `memetrader-api` responded, but the body did not decode into the
    /// shape this page expected.
    #[error("unexpected response from memetrader-api: {0}")]
    BadResponse(String),
    /// The on-disk kill-switch file could not be read (permissions,
    /// corrupt JSON, ...). Never treated as "not tripped" by default —
    /// see `components::kill_banner`.
    #[error("could not read kill switch state: {0}")]
    KillState(String),
}

impl IntoResponse for DashboardError {
    fn into_response(self) -> Response {
        let (status, label) = match &self {
            DashboardError::ApiUnavailable(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "memetrader-api unavailable",
            ),
            DashboardError::BadResponse(_) => (
                StatusCode::BAD_GATEWAY,
                "memetrader-api returned something this page could not read",
            ),
            DashboardError::KillState(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not read kill switch state",
            ),
        };
        tracing::warn!(error = %self, "dashboard page error");
        let body = crate::pages::layout(
            "memetrader-dashboard: error",
            "",
            &format!(
                "<p class=\"error\">{label}.</p><p class=\"hint\">Check that \
                 <code>memetrader-api</code> is running and that \
                 <code>MEMETRADER_API_TOKEN</code> matches it.</p>"
            ),
        );
        (status, Html(body)).into_response()
    }
}
