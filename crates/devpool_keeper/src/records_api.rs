//! Indexer-backed read routes for builders, holders and agents:
//! - `GET /v1/devs/{wallet}`: the dev credit record;
//! - `GET /v1/holders/{wallet}`: a wallet's positions in Parabolic launches;
//! - `GET /v1/launches/{mint}/holders?limit=`;
//! - `GET /v1/launches/{mint}/trades?limit=&before_slot=`;
//! - `GET /v1/launches/{mint}/stats`;
//! - `GET /v1/stats`: platform totals.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use parabolic_index::records;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

pub struct RecordsState {
    pub db: PgPool,
}

fn reply(r: anyhow::Result<Option<Value>>, what: &str) -> Response {
    match r {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": format!("no {what}") }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{e:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct Page {
    limit: Option<i64>,
    before_slot: Option<i64>,
}

async fn dev(State(s): State<Arc<RecordsState>>, Path(w): Path<String>) -> Response {
    let r = records::dev_record(&s.db, &w).await.map(|o| {
        o.map(|mut v| {
            v["venues"] = json!(parabolic_venues::wallet_links(&w, crate::serve::venue_cluster()));
            v
        })
    });
    reply(r, "Parabolic record for this wallet")
}

async fn holder(State(s): State<Arc<RecordsState>>, Path(w): Path<String>) -> Response {
    reply(
        records::holder_positions(&s.db, &w).await.map(|p| Some(json!({ "wallet": w, "positions": p }))),
        "positions",
    )
}

async fn holders(State(s): State<Arc<RecordsState>>, Path(m): Path<String>, Query(p): Query<Page>) -> Response {
    reply(
        records::launch_holders(&s.db, &m, p.limit.unwrap_or(50)).await.map(|h| Some(json!({ "mint": m, "holders": h }))),
        "holders",
    )
}

async fn trades(State(s): State<Arc<RecordsState>>, Path(m): Path<String>, Query(p): Query<Page>) -> Response {
    reply(
        records::launch_trades(&s.db, &m, p.limit.unwrap_or(50), p.before_slot)
            .await
            .map(|t| Some(json!({ "mint": m, "trades": t }))),
        "trades",
    )
}

async fn stats(State(s): State<Arc<RecordsState>>, Path(m): Path<String>) -> Response {
    reply(records::launch_stats(&s.db, &m).await, "Parabolic launch with this mint")
}

async fn platform(State(s): State<Arc<RecordsState>>) -> Response {
    reply(records::platform_stats(&s.db).await.map(Some), "stats")
}

pub fn router(state: Arc<RecordsState>) -> Router {
    Router::new()
        .route("/v1/devs/{wallet}", get(dev))
        .route("/v1/holders/{wallet}", get(holder))
        .route("/v1/launches/{mint}/holders", get(holders))
        .route("/v1/launches/{mint}/trades", get(trades))
        .route("/v1/launches/{mint}/stats", get(stats))
        .route("/v1/stats", get(platform))
        .with_state(state)
}
