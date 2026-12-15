//! `GET /v1/check?q=<handle|wallet|mint>&claimed_wins=N`: which claims
//! about a builder or coin are real (crate `verified::claims`). The
//! handle -> wallet registry is the verifier's evidence directory.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rpc::Pool;
use serde::Deserialize;
use solana_sdk::pubkey::Pubkey;
use verified::claims::{check, load_registry, ClaimCtx};

pub struct ClaimsState {
    pub pool: Pool,
    pub explorer_suffix: String,
    pub dbc_configs: Vec<Pubkey>,
    pub evidence_dir: PathBuf,
    pub http: reqwest::Client,
}

#[derive(Deserialize)]
pub struct CheckQuery {
    q: String,
    claimed_wins: Option<u32>,
}

async fn check_claim(State(s): State<Arc<ClaimsState>>, Query(p): Query<CheckQuery>) -> Response {
    let q = p.q.trim();
    if q.is_empty() || q.len() > 64 || !q.chars().all(|c| c.is_ascii_alphanumeric() || "-_@".contains(c)) {
        return (StatusCode::BAD_REQUEST, "q must be a handle, wallet or mint").into_response();
    }
    let registry = load_registry(&s.evidence_dir);
    let ctx = ClaimCtx {
        http: &s.http,
        pool: &s.pool,
        explorer_suffix: &s.explorer_suffix,
        dbc_configs: &s.dbc_configs,
        registry: Some(&registry),
    };
    Json(check(&ctx, q, p.claimed_wins).await).into_response()
}

pub fn router(state: Arc<ClaimsState>) -> Router {
    Router::new()
        .route("/v1/check", get(check_claim))
        .with_state(state)
}
