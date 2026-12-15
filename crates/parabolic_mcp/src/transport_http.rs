//! Streamable HTTP transport (MCP spec 2025-06-18): the same JSON-RPC
//! dispatch `protocol::handle` already does for stdio (`tools::list` /
//! `tools::call`, nothing duplicated here), reachable over HTTP so a
//! remote client (a Claude custom connector, a ChatGPT Apps SDK app, or
//! `npx @modelcontextprotocol/inspector`) can call it without a local
//! process.
//!
//! - `POST /mcp`: one JSON-RPC message in the body, one JSON-RPC reply in
//!   the response body (`202 Accepted`, no body, for a notification).
//! - `GET /mcp`: the server-initiated SSE stream the spec allows. Every
//!   Parabolic tool today is plain request/response (no async push), so
//!   this stream only keeps the connection open with periodic pings.
//! - `DELETE /mcp`: ends a session.
//!
//! Sessions: `initialize` gets a fresh `Mcp-Session-Id`; a later request
//! naming an unknown one is refused. A client that never sends the header
//! runs stateless (the spec allows a server to issue no session id; this
//! one always does on `initialize`, but doesn't require the header back
//! unless it recognizes it).
//!
//! Auth is a bearer token (`PARABOLIC_MCP_TOKEN`) as an OAuth-ready
//! placeholder: see `apps/parabolic/README.md` for what real OAuth needs
//! once this has a public URL.

use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use futures_util::stream;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::ctx::Ctx;
use crate::protocol;

const SESSION_HEADER: &str = "mcp-session-id";
const PING_INTERVAL: Duration = Duration::from_secs(25);

#[derive(Clone)]
pub struct HttpState {
    ctx: Arc<Ctx>,
    /// `None`: no auth configured, every request is let through (logged
    /// once at startup). `Some`: the exact bearer token every request's
    /// `Authorization: Bearer <token>` header must match.
    token: Option<String>,
    sessions: Arc<Mutex<HashSet<String>>>,
}

impl HttpState {
    pub fn new(ctx: Ctx) -> Self {
        let token = std::env::var("PARABOLIC_MCP_TOKEN").ok();
        if token.is_none() {
            tracing::warn!(
                "PARABOLIC_MCP_TOKEN not set: parabolic-mcp-http is reachable with no auth"
            );
        }
        Self::with_token(ctx, token)
    }

    /// Same as `new`, but with an explicit token instead of reading
    /// `PARABOLIC_MCP_TOKEN` from the process environment — what the
    /// tests below use, so two tests asserting opposite auth outcomes
    /// never race on a shared env var.
    pub fn with_token(ctx: Ctx, token: Option<String>) -> Self {
        Self {
            ctx: Arc::new(ctx),
            token,
            sessions: Arc::new(Mutex::new(HashSet::new())),
        }
    }
}

pub fn router(state: HttpState) -> Router {
    Router::new()
        .route("/mcp", post(post_mcp).get(get_mcp).delete(delete_mcp))
        .with_state(state)
}

fn authorized(state: &HttpState, headers: &HeaderMap) -> bool {
    match &state.token {
        None => true,
        Some(expected) => headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|got| got == expected)
            .unwrap_or(false),
    }
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        "missing or invalid bearer token",
    )
        .into_response()
}

fn rpc_error(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn post_mcp(State(state): State<HttpState>, headers: HeaderMap, body: Bytes) -> Response {
    if !authorized(&state, &headers) {
        return unauthorized();
    }

    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            let body = rpc_error(Value::Null, -32700, format!("parse error: {e}"));
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, "application/json")],
                serde_json::to_string(&body).unwrap_or_default(),
            )
                .into_response();
        }
    };

    let is_initialize = msg.get("method").and_then(Value::as_str) == Some("initialize");
    if !is_initialize {
        if let Some(id) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) {
            if !state.sessions.lock().await.contains(id) {
                return (StatusCode::NOT_FOUND, "unknown Mcp-Session-Id").into_response();
            }
        }
        // No header at all: a client that doesn't track sessions runs
        // stateless against this (stateless) tool surface.
    }

    let reply = protocol::handle(&state.ctx, msg).await;
    let Some(reply) = reply else {
        // A notification (no `id`): the spec wants 202, no body.
        return StatusCode::ACCEPTED.into_response();
    };

    let mut resp = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(&reply).unwrap_or_default(),
    )
        .into_response();

    if is_initialize {
        let new_id = Uuid::new_v4().to_string();
        state.sessions.lock().await.insert(new_id.clone());
        if let Ok(hv) = HeaderValue::from_str(&new_id) {
            resp.headers_mut().insert(SESSION_HEADER, hv);
        }
    }
    resp
}

async fn get_mcp(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return unauthorized();
    }
    let stream = stream::unfold((), |()| async {
        tokio::time::sleep(PING_INTERVAL).await;
        Some((Ok::<Event, Infallible>(Event::default().comment("ping")), ()))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

async fn delete_mcp(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return unauthorized();
    }
    if let Some(id) = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok()) {
        state.sessions.lock().await.remove(id);
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn test_ctx() -> Ctx {
        // Same construction `parabolic_mcp.rs` uses, pointed at devnet
        // with no network calls made by these tests (tools/list and
        // initialize never touch the RPC pool).
        std::env::set_var("PARABOLIC_RPC_URL", "https://api.devnet.solana.com");
        std::env::remove_var("PARABOLIC_API_URL");
        Ctx::from_env().expect("ctx from env")
    }

    #[tokio::test]
    async fn initialize_then_tools_list_without_token() {
        let app = router(HttpState::new(test_ctx()));

        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let res = app
            .clone()
            .oneshot(
                Request::post("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(init.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let session = res
            .headers()
            .get(SESSION_HEADER)
            .expect("session header")
            .to_str()
            .unwrap()
            .to_string();

        let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let res = app
            .oneshot(
                Request::post("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(SESSION_HEADER, session)
                    .body(Body::from(list.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let tools = body["result"]["tools"].as_array().expect("tools array");
        assert_eq!(tools.len(), 48, "expected all 48 tools over HTTP");
    }

    #[tokio::test]
    async fn unknown_session_id_is_rejected() {
        let app = router(HttpState::new(test_ctx()));
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        let res = app
            .oneshot(
                Request::post("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(SESSION_HEADER, "does-not-exist")
                    .body(Body::from(list.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn bearer_token_enforced_when_set() {
        // `with_token`, not `new`: a token passed explicitly, never through
        // the process environment, so this can't race another test over a
        // shared `PARABOLIC_MCP_TOKEN` var.
        let app = router(HttpState::with_token(
            test_ctx(),
            Some("secret-token".to_string()),
        ));

        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        let res = app
            .clone()
            .oneshot(
                Request::post("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(list.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let res = app
            .oneshot(
                Request::post("/mcp")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer secret-token")
                    .body(Body::from(list.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
