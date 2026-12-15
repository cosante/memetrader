//! Chapter routes (plan #11), indexer-backed:
//! - `GET /v1/chapters` and `GET /v1/leaderboard`: every chapter ranked by
//!   the Wilson lower bound of its clean-launch rate;
//! - `GET /v1/chapters/{slug}`: one chapter, its members (with signatures)
//!   and its Launch Friday picks;
//! - `GET /v1/chapters/{slug}/treasury`: the chapter's registered pool
//!   wallet, its lifetime ecosystem accrual and which launches funded it
//!   (`parabolic_lock_launch`'s chapter-backing default, read back) —
//!   what `parabolic_mcp` reads to decide whether to default a launch's
//!   `ecosystem_treasury` to it, and what a chapter lead checks has
//!   actually been earned;
//! - `POST /v1/chapters/join`: a dev's signed join;
//! - `POST /v1/chapters/endorse`: the lead's signed endorsement;
//! - `POST /v1/chapters/friday`: the lead's signed Launch Friday pick.
//!
//! Chapters themselves are registered by the operator (CLI), never here.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use parabolic_index::chapters::{self, EndorseRequest, FridayPick, JoinRequest};
use serde_json::json;
use sqlx::PgPool;

pub struct ChaptersState {
    pub db: PgPool,
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

async fn leaderboard(State(s): State<Arc<ChaptersState>>) -> Response {
    match chapters::leaderboard(&s.db).await {
        Ok(rows) => Json(json!({
            "ranking": "Wilson 95% lower bound of clean launches / launches; a clean launch never exited its lock before vesting ended",
            "as_of": now(),
            "chapters": rows,
        }))
        .into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn detail(State(s): State<Arc<ChaptersState>>, Path(slug): Path<String>) -> Response {
    match chapters::detail(&s.db, &slug).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => err(StatusCode::NOT_FOUND, format!("no chapter {slug}")),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn treasury(State(s): State<Arc<ChaptersState>>, Path(slug): Path<String>) -> Response {
    match chapters::treasury(&s.db, &slug).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => err(StatusCode::NOT_FOUND, format!("no chapter {slug}")),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn join(State(s): State<Arc<ChaptersState>>, Json(r): Json<JoinRequest>) -> Response {
    match chapters::join(&s.db, &r, now()).await {
        Ok(()) => Json(json!({ "chapter": r.chapter, "dev": r.dev, "member": true })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn endorse(State(s): State<Arc<ChaptersState>>, Json(r): Json<EndorseRequest>) -> Response {
    match chapters::endorse(&s.db, &r, now()).await {
        Ok(()) => Json(json!({ "chapter": r.chapter, "dev": r.dev, "endorsed": true })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn friday(State(s): State<Arc<ChaptersState>>, Json(r): Json<FridayPick>) -> Response {
    match chapters::pick_friday(&s.db, &r, now()).await {
        Ok(()) => Json(json!({ "chapter": r.chapter, "friday": r.friday, "schedule_id": r.schedule_id })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

pub fn router(state: Arc<ChaptersState>) -> Router {
    Router::new()
        .route("/v1/chapters", get(leaderboard))
        .route("/v1/leaderboard", get(leaderboard))
        .route("/v1/chapters/join", post(join))
        .route("/v1/chapters/endorse", post(endorse))
        .route("/v1/chapters/friday", post(friday))
        .route("/v1/chapters/{slug}", get(detail))
        .route("/v1/chapters/{slug}/treasury", get(treasury))
        .with_state(state)
}
