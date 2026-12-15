//! `GET /v1/badges/{wallet}?github=&earn=`: badge v1 (crate `verified`)
//! with the wallet's Parabolic launches from chain. Results are cached per
//! query for 10 minutes: a badge reads GitHub (60 unauthenticated calls an
//! hour), Superteam Earn and mainnet history.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rpc::Pool;
use serde::Deserialize;
use solana_sdk::pubkey::Pubkey;
use verified::badge::{build, chain_launches, Badge, BadgeInputs};

const TTL: Duration = Duration::from_secs(600);

type Key = (String, Option<String>, Option<String>);

pub struct BadgeState {
    /// Cluster the launches live on (dev-pool program).
    pub launches_rpc: Pool,
    pub explorer_suffix: String,
    /// Read-only mainnet, for Earn payout matching.
    pub mainnet_rpc_url: String,
    pub http: reqwest::Client,
    cache: Mutex<HashMap<Key, (Instant, Badge)>>,
}

impl BadgeState {
    pub fn new(launches_rpc: Pool, explorer_suffix: String, mainnet_rpc_url: String) -> Self {
        Self {
            launches_rpc,
            explorer_suffix,
            mainnet_rpc_url,
            http: reqwest::Client::builder()
                .user_agent("parabolic-verified/0.1")
                .timeout(Duration::from_secs(20))
                .build()
                .expect("static client"),
            cache: Mutex::new(HashMap::new()),
        }
    }
}

#[derive(Deserialize)]
pub struct BadgeQuery {
    github: Option<String>,
    earn: Option<String>,
}

fn valid_handle(s: &str) -> bool {
    !s.is_empty() && s.len() <= 39 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

async fn badge(
    State(state): State<Arc<BadgeState>>,
    Path(wallet): Path<String>,
    Query(q): Query<BadgeQuery>,
) -> Response {
    let Ok(key) = wallet.parse::<Pubkey>() else {
        return (StatusCode::BAD_REQUEST, "wallet is not a valid pubkey").into_response();
    };
    if [&q.github, &q.earn].into_iter().flatten().any(|h| !valid_handle(h)) {
        return (StatusCode::BAD_REQUEST, "github and earn must be plain usernames").into_response();
    }
    let cache_key: Key = (wallet.clone(), q.github.clone(), q.earn.clone());
    if let Some((at, b)) = state.cache.lock().expect("cache lock").get(&cache_key) {
        if at.elapsed() < TTL {
            return Json(b.clone()).into_response();
        }
    }
    let mut inputs = BadgeInputs::default();
    let mut note = None;
    match chain_launches(&state.launches_rpc, &key, &state.explorer_suffix).await {
        Ok(l) => inputs.launches = l,
        Err(e) => note = Some(format!("launch lookup failed: {e:#}")),
    }
    let mut b = build(&state.http, &state.mainnet_rpc_url, &key, q.github.as_deref(), q.earn.as_deref(), inputs).await;
    b.notes.extend(note);
    state
        .cache
        .lock()
        .expect("cache lock")
        .insert(cache_key, (Instant::now(), b.clone()));
    Json(b).into_response()
}

pub fn router(state: Arc<BadgeState>) -> Router {
    Router::new()
        .route("/v1/badges/{wallet}", get(badge))
        .with_state(state)
}
