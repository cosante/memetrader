//! Thin `reqwest` client over `memetrader-api`'s own GET-only read
//! routes (`/v1/tools/get_policy_public`, `/v1/tools/get_pnl`,
//! `/v1/tools/get_positions`, `/v1/tools/get_ledger`,
//! `/v1/tools/get_audit_tail`, `/v1/tools/list_alphas`, and
//! `/v1/tools/get_strategies`, the one new read-only route this crate
//! adds to `api` — see that crate's `routes.rs` doc comment, deviation
//! 5, for why).
//!
//! This dashboard never opens `storage::Db`/`policy::Policy` itself —
//! every number on every page is the exact JSON an already-shipped,
//! already-tested `memetrader-api` route produced, not a
//! re-derivation. See `state.rs` for the one deliberate exception
//! (reading the kill-switch file directly) and `README.md`.

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;

use crate::error::DashboardError;

/// Env var pointing at a running `memetrader-api`. Defaults to that
/// binary's own default bind (`127.0.0.1:8089`, see
/// `crates/api/src/bin/memetrader-api.rs`).
pub const API_BASE_ENV: &str = "MEMETRADER_DASHBOARD_API_BASE";
/// Same env var `memetrader-api` itself reads for its bearer token
/// (`crates/api/src/auth.rs::API_TOKEN_ENV`) — this dashboard is just
/// another localhost caller of that server, never a second place that
/// mints or stores its own token.
pub const API_TOKEN_ENV: &str = "MEMETRADER_API_TOKEN";
const DEFAULT_API_BASE: &str = "http://127.0.0.1:8089";

#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl ApiClient {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build()
                .expect("reqwest client builds with no custom TLS config"),
            base: base.into(),
            token: token.into(),
        }
    }

    /// Reads [`API_BASE_ENV`]/[`API_TOKEN_ENV`], falling back to
    /// `memetrader-api`'s own default bind and an empty token (which
    /// will simply get a `401` back from a real server requiring one —
    /// never silently treated as "no auth needed").
    pub fn from_env() -> Self {
        let base = std::env::var(API_BASE_ENV).unwrap_or_else(|_| DEFAULT_API_BASE.to_string());
        let token = std::env::var(API_TOKEN_ENV).unwrap_or_default();
        Self::new(base, token)
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        path_and_query: &str,
    ) -> Result<T, DashboardError> {
        let url = format!("{}{}", self.base, path_and_query);
        let response = self
            .http
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| DashboardError::ApiUnavailable(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(DashboardError::ApiUnavailable(format!(
                "{path_and_query} returned {status}"
            )));
        }
        response
            .json::<T>()
            .await
            .map_err(|e| DashboardError::BadResponse(format!("{path_and_query}: {e}")))
    }

    /// `GET /v1/tools/get_policy_public` — a bare `PublicPolicyView`,
    /// never wrapped in a `types::ToolResult` envelope (see
    /// `crates/api/src/routes.rs::get_policy_public`).
    pub async fn policy(&self) -> Result<types::PublicPolicyView, DashboardError> {
        self.get_json("/v1/tools/get_policy_public").await
    }

    /// `GET /v1/tools/get_pnl`.
    pub async fn pnl(&self) -> Result<types::ToolResult<report::PnlSection>, DashboardError> {
        self.get_json("/v1/tools/get_pnl").await
    }

    /// `GET /v1/tools/get_positions` — a bare array, never wrapped.
    pub async fn positions(&self) -> Result<Vec<positions::ManagedPosition>, DashboardError> {
        self.get_json("/v1/tools/get_positions").await
    }

    /// `GET /v1/tools/get_ledger?since=...`.
    pub async fn ledger(
        &self,
        since: DateTime<Utc>,
    ) -> Result<types::ToolResult<Vec<report::LineTotals>>, DashboardError> {
        self.get_json(&format!(
            "/v1/tools/get_ledger?since={}",
            encode_timestamp(since)
        ))
        .await
    }

    /// `GET /v1/tools/get_audit_tail?since=...&limit=...`.
    pub async fn audit_tail(
        &self,
        since: DateTime<Utc>,
        limit: usize,
    ) -> Result<types::ToolResult<Vec<storage::ReportRow>>, DashboardError> {
        self.get_json(&format!(
            "/v1/tools/get_audit_tail?since={}&limit={limit}",
            encode_timestamp(since)
        ))
        .await
    }

    /// `GET /v1/tools/list_alphas?since=...`.
    pub async fn alphas(
        &self,
        since: DateTime<Utc>,
    ) -> Result<types::ToolResult<Vec<alpha::AlphaCandidate>>, DashboardError> {
        self.get_json(&format!(
            "/v1/tools/list_alphas?since={}",
            encode_timestamp(since)
        ))
        .await
    }

    /// `GET /v1/tools/get_strategies?since=...` — the one new read-only
    /// route this crate adds to `api` (see `crates/api/src/routes.rs`
    /// deviation 5): per-strategy attribution plus every
    /// promotion/rollback decision since `since`.
    pub async fn strategies(
        &self,
        since: DateTime<Utc>,
    ) -> Result<types::ToolResult<report::StrategiesSection>, DashboardError> {
        self.get_json(&format!(
            "/v1/tools/get_strategies?since={}",
            encode_timestamp(since)
        ))
        .await
    }

    /// `GET /v1/alerts?since=...&limit=...` (`crates/api/src/routes.rs`
    /// deviation 6): the MEM-15 merged alerts feed, owner view.
    pub async fn alerts(
        &self,
        since: DateTime<Utc>,
        limit: usize,
    ) -> Result<alerts::AlertBatch, DashboardError> {
        #[derive(serde::Deserialize)]
        struct Envelope {
            state: alerts::AlertBatch,
        }
        let env: Envelope = self
            .get_json(&format!(
                "/v1/alerts?since={}&limit={limit}",
                encode_timestamp(since)
            ))
            .await?;
        Ok(env.state)
    }
}

/// `axum`'s `Query<DateTime<Utc>>` extractor (used by every `since`
/// route in `crates/api/src/routes.rs`) percent-decodes the query
/// string before parsing RFC 3339, so the only characters an RFC 3339
/// timestamp contains that are not already query-string-safe (`:` and
/// a leading `+` in some offsets) need escaping here — a plain,
/// targeted replace instead of pulling in a whole URL-encoding crate
/// for this one call site.
fn encode_timestamp(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339().replace('+', "%2B").replace(':', "%3A")
}
