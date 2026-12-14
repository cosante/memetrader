//! `api`: HTTP twin of `mcp_server`'s tools (axum), for agents that
//! prefer REST over the stdio JSON-RPC transport. See `README.md` for
//! this crate's documented deviations and `src/routes.rs` for the one
//! HTTP route per MCP tool.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-35-api.md` and
//! `plans/ss-2026-11-15/file-tree/35-api.md` for the full spec this
//! crate implements.
//!
//! **Local-only by default.** [`run`] binds `127.0.0.1` unless
//! `MEMETRADER_API_BIND` says otherwise, and every `/v1/*` route is
//! gated by [`auth::require_token`] — see that module's own doc comment.
//! This build never reads or logs a trading key: nothing in this crate
//! depends on `keystore`/`signer`, and every binary built from it goes
//! through `logredact::install` before logging anything.
//!
//! **Never raises a cap, clears the kill switch, or exports the
//! keystore** — structurally, not by convention: there is no
//! `set_caps`/`export_key`/`disable_kill`/`raise_launch_cap` route
//! anywhere in `routes::tool_router`, the same absence
//! `mcp_server::tools::forbidden` already enforces for the stdio
//! transport (see `tests/parity.rs`).

#![forbid(unsafe_code)]

pub mod auth;
pub mod error;
pub mod routes;

use std::sync::Arc;

pub use auth::ApiToken;
pub use error::ApiError;

/// Everything one HTTP server instance needs to answer a request — the
/// mirror of `mcp_server::McpServer` for this transport. Per FP-35's own
/// "Key traits" line.
pub trait ApiState: Send + Sync + 'static {
    fn mcp(&self) -> &mcp_server::McpServer;
    fn token(&self) -> &ApiToken;
}

/// The one real [`ApiState`] implementation: an already-built
/// `mcp_server::McpServer` (built the same way `cli::build_server` and
/// `memetrader-mcp`'s own `main` build one) plus this run's [`ApiToken`].
pub struct AppState {
    pub mcp: mcp_server::McpServer,
    pub token: ApiToken,
}

impl ApiState for AppState {
    fn mcp(&self) -> &mcp_server::McpServer {
        &self.mcp
    }
    fn token(&self) -> &ApiToken {
        &self.token
    }
}

/// Type-erased shared state every route/middleware extracts via
/// `axum::extract::State<SharedState>` — lets [`build_router`] stay a
/// plain function over any [`ApiState`] impl without becoming generic
/// itself.
pub type SharedState = Arc<dyn ApiState>;

/// Builds the full router: every `/v1/*` tool/resource route behind
/// [`auth::require_token`], plus an unauthenticated `/health`, with a
/// `tower_http::trace::TraceLayer` over everything so every request is
/// traced the same redacted way every other binary in this workspace
/// logs (see `src/bin/memetrader-api.rs`'s own `logredact::install`
/// call).
pub fn build_router(state: SharedState) -> axum::Router {
    let protected = routes::tool_router()
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::require_token,
        ))
        .with_state(state);

    axum::Router::new()
        .route("/health", axum::routing::get(routes::health))
        .merge(protected)
        .layer(tower::ServiceBuilder::new().layer(tower_http::trace::TraceLayer::new_for_http()))
}

/// Opens a real `storage::Db` at `db_path` and builds the same
/// `mcp_server::McpServer` `cli::build_server`/`memetrader-mcp`'s `main`
/// build — real `portfolio`/`positions` state, hydrated from whatever a
/// prior process already persisted to `db_path` (see `positions::
/// DefaultPositionManager::with_store`/`portfolio::DefaultPortfolio::
/// with_store`, and `cli::build_server`'s own doc comment for the
/// "two separate position managers" bug this fixes), policy loaded from
/// `POLICY.toml`/`MEMETRADER_POLICY_PATH`, falling back to the
/// workspace's own conservative default, same as every other binary
/// here.
pub fn build_state(db_path: &str) -> Result<AppState, String> {
    let store = Arc::new(
        storage::open(db_path).map_err(|e| format!("could not open store at {db_path}: {e}"))?,
    );
    let policy = {
        use policy::PolicySource;
        policy::FileSource::from_env_or("./POLICY.toml")
            .load()
            .unwrap_or_else(|_| default_policy())
    };
    let store_dyn: Arc<dyn storage::Store> = store.clone();
    let positions: Arc<dyn positions::PositionManager> = Arc::new(
        positions::DefaultPositionManager::with_store(store_dyn.clone())
            .map_err(|e| format!("could not hydrate positions from {db_path}: {e}"))?,
    );
    let portfolio: Arc<dyn portfolio::PortfolioView> = Arc::new(
        portfolio::DefaultPortfolio::with_store(
            Arc::clone(&positions),
            store_dyn,
            types::UsdMicros::ZERO,
        )
        .map_err(|e| format!("could not hydrate portfolio cash from {db_path}: {e}"))?,
    );
    let mcp = mcp_server::McpServer::new(store, portfolio, positions, policy);
    Ok(AppState {
        mcp,
        token: ApiToken::from_env_or_generate(),
    })
}

fn default_policy() -> policy::Policy {
    policy::Policy {
        mode: types::Mode::Paper,
        kill_switch_path: std::env::var(kill::KILL_PATH_ENV)
            .unwrap_or_else(|_| "./data/KILL".to_string())
            .into(),
        caps: policy::Caps::conservative_default(),
        venues: Default::default(),
        budget: Default::default(),
        flags: Default::default(),
        quotas: Default::default(),
        votes: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    fn test_state(token: &str) -> (tempfile::TempDir, SharedState) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lib_test.redb");
        let mcp = {
            let store = Arc::new(storage::open(&db_path).unwrap());
            let positions: Arc<dyn positions::PositionManager> =
                Arc::new(positions::DefaultPositionManager::new());
            let portfolio: Arc<dyn portfolio::PortfolioView> =
                Arc::new(portfolio::DefaultPortfolio::new(
                    Arc::new(positions::DefaultPositionManager::new()),
                    types::UsdMicros::ZERO,
                ));
            mcp_server::McpServer::new(store, portfolio, positions, default_policy())
        };
        let state: SharedState = Arc::new(AppState {
            mcp,
            token: ApiToken::new(token),
        });
        (dir, state)
    }

    #[tokio::test]
    async fn health_needs_no_token() {
        let (_dir, state) = test_state("t");
        let router = build_router(state);
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_tool_route_without_a_token_is_unauthorized() {
        let (_dir, state) = test_state("t");
        let router = build_router(state);
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/v1/tools/get_pnl")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_tool_route_with_the_right_token_succeeds() {
        let (_dir, state) = test_state("right-token");
        let router = build_router(state);
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/v1/tools/get_pnl")
                    .header(header::AUTHORIZATION, "Bearer right-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn no_forbidden_tool_route_exists() {
        let (_dir, state) = test_state("right-token");
        let router = build_router(state);
        for forbidden in mcp_server::tools::forbidden::FORBIDDEN_TOOL_NAMES {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/v1/tools/{forbidden}"))
                        .header(header::AUTHORIZATION, "Bearer right-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
        }
    }

    /// `get_strategies` (routes.rs deviation 5) is not a
    /// `mcp_server::ToolName`, but it is a real registered GET route —
    /// a fresh store with no attribution/promotion rows yet still
    /// answers `200` with an empty section, not a 404/500.
    #[tokio::test]
    async fn get_strategies_route_answers_with_an_empty_section() {
        let (_dir, state) = test_state("right-token");
        let router = build_router(state);
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/v1/tools/get_strategies?since=2020-01-01T00%3A00%3A00Z")
                    .header(header::AUTHORIZATION, "Bearer right-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["ok"], serde_json::json!(true));
        assert!(body["state"]["attribution"].as_array().unwrap().is_empty());
    }

    /// MEM-15 `/v1/alerts` (routes.rs deviation 6): token-gated, answers
    /// with the merged batch, and refuses a bad parameter with 400.
    #[tokio::test]
    async fn alerts_route_is_gated_and_validates() {
        let (_dir, state) = test_state("right-token");
        let router = build_router(state);
        let call = |uri: &str, auth: bool| {
            let mut b = Request::builder().uri(uri.to_string());
            if auth {
                b = b.header(header::AUTHORIZATION, "Bearer right-token");
            }
            router.clone().oneshot(b.body(Body::empty()).unwrap())
        };
        assert_eq!(
            call("/v1/alerts", false).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let ok = call("/v1/alerts?since=2020-01-01T00%3A00%3A00Z", true)
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(ok.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["ok"], serde_json::json!(true));
        assert!(body["state"]["alerts"].is_array());
        let atom = call("/v1/alerts?format=atom&audience=public", true)
            .await
            .unwrap();
        assert_eq!(atom.status(), StatusCode::OK);
        assert!(atom.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/atom+xml"));
        assert_eq!(
            call("/v1/alerts?min_severity=loud", true)
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call("/v1/alerts?format=rss", true).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
}
