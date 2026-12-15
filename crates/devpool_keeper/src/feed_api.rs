//! Indexer-backed routes (need `--database-url`):
//! - `POST /v1/launches/schedule`: a verified dev's signed launch announcement;
//! - `GET /v1/launches/scheduled`: upcoming announced launches;
//! - `GET /v1/feed?after=&limit=&mint=&dev=`: the transparency feed, in order;
//! - `GET /v1/feed/verified`: mints a trading agent may treat as verified
//!   (locked, dev verification active, no early exit).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use devpool_client::{verified_dev_pda, VerifiedDevAccount};
use parabolic_index::schedule::{self, ScheduleRequest, MARKS};
use rpc::{AccountFetcher, Pool};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

pub struct FeedState {
    pub db: PgPool,
    pub pool: Pool,
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn schedule_launch(State(s): State<Arc<FeedState>>, Json(req): Json<ScheduleRequest>) -> Response {
    let now = chrono::Utc::now().timestamp();
    let dev = match req.validate(now) {
        Ok(d) => d,
        Err(e) => return err(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let record = match s.pool.get_account(&verified_dev_pda(&dev).0).await {
        Ok(Some(a)) => base64::engine::general_purpose::STANDARD
            .decode(&a.data_base64)
            .ok()
            .and_then(|d| VerifiedDevAccount::decode(&d).ok()),
        Ok(None) => None,
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("chain read failed: {e}")),
    };
    if !record.is_some_and(|r| !r.revoked && r.expires_at > now) {
        return err(StatusCode::FORBIDDEN, "only devs with an active Parabolic verification can schedule");
    }
    match schedule::insert(&s.db, &req).await {
        Ok(id) => Json(json!({ "id": id, "at": req.at, "countdown_marks_secs": MARKS })).into_response(),
        Err(e) => err(StatusCode::CONFLICT, format!("{e:#}")),
    }
}

async fn scheduled(State(s): State<Arc<FeedState>>) -> Response {
    let now = chrono::Utc::now().timestamp();
    match sqlx::query(
        "SELECT id, dev, name, symbol, planned_at FROM parabolic.launch_schedules
          WHERE NOT cancelled AND planned_at > $1 ORDER BY planned_at LIMIT 100",
    )
    .bind(now - 3600)
    .fetch_all(&s.db)
    .await
    {
        Ok(rows) => Json(
            rows.iter()
                .map(|r| json!({ "id": r.get::<i64, _>(0), "dev": r.get::<String, _>(1), "name": r.get::<String, _>(2),
                                 "symbol": r.get::<String, _>(3), "at": r.get::<i64, _>(4) }))
                .collect::<Vec<Value>>(),
        )
        .into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct FeedQuery {
    #[serde(default)]
    after: i64,
    limit: Option<i64>,
    mint: Option<String>,
    dev: Option<String>,
}

async fn feed(State(s): State<Arc<FeedState>>, Query(q): Query<FeedQuery>) -> Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    match sqlx::query(
        "SELECT f.id, f.kind, f.mint, f.actor, f.lamports, f.tokens, f.signature, f.block_time, f.data
           FROM parabolic.feed_items f LEFT JOIN parabolic.launches l ON l.mint = f.mint
          WHERE f.id > $1 AND ($2::text IS NULL OR f.mint = $2) AND ($3::text IS NULL OR f.actor = $3 OR l.dev = $3)
          ORDER BY f.id LIMIT $4",
    )
    .bind(q.after)
    .bind(&q.mint)
    .bind(&q.dev)
    .bind(limit)
    .fetch_all(&s.db)
    .await
    {
        Ok(rows) => {
            let items: Vec<Value> = rows
                .iter()
                .map(|r| json!({ "id": r.get::<i64, _>(0), "kind": r.get::<String, _>(1), "mint": r.get::<Option<String>, _>(2),
                                 "actor": r.get::<Option<String>, _>(3), "lamports": r.get::<Option<i64>, _>(4),
                                 "tokens": r.get::<Option<i64>, _>(5), "signature": r.get::<String, _>(6),
                                 "block_time": r.get::<Option<i64>, _>(7), "data": r.get::<Value, _>(8) }))
                .collect();
            let next = items.last().and_then(|i| i["id"].as_i64()).unwrap_or(q.after);
            Json(json!({ "items": items, "next_after": next })).into_response()
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn verified_mints(State(s): State<Arc<FeedState>>) -> Response {
    let now = chrono::Utc::now().timestamp();
    match sqlx::query(
        "SELECT l.mint, l.dev, l.committed_lock_amount - l.released_tokens AS locked, l.vesting_start + l.vesting_duration_secs AS vesting_end
           FROM parabolic.launches l JOIN parabolic.devs d ON d.wallet = l.dev
          WHERE NOT (l.forfeited AND l.forfeited_at < l.vesting_start + l.vesting_duration_secs)
            AND NOT d.revoked AND d.expires_at > $1
          ORDER BY l.mint",
    )
    .bind(now)
    .fetch_all(&s.db)
    .await
    {
        Ok(rows) => Json(json!({
            "policy": "treat only these mints as verified Parabolic launches; anything else is unverified",
            "as_of": now,
            "mints": rows.iter().map(|r| json!({ "mint": r.get::<String, _>(0), "dev": r.get::<String, _>(1),
                "locked_tokens": r.get::<i64, _>(2), "vesting_end": r.get::<i64, _>(3) })).collect::<Vec<Value>>(),
        }))
        .into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub fn router(state: Arc<FeedState>) -> Router {
    Router::new()
        .route("/v1/launches/schedule", post(schedule_launch))
        .route("/v1/launches/scheduled", get(scheduled))
        .route("/v1/feed", get(feed))
        .route("/v1/feed/verified", get(verified_mints))
        .with_state(state)
}
