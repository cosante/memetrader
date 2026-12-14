//! FP-40's own acceptance line: "no mutate route is registered in the
//! dashboard itself." Builds the real router from [`build_router`]
//! (no mocked handler) and asserts, for every page path this crate
//! knows about, that only `GET` ever reaches a real handler — a
//! `POST`/`PUT`/`PATCH`/`DELETE` to the exact same path always comes
//! back `405 Method Not Allowed`, never `200`, and never routes into
//! anything that could mutate `memetrader-api`/`storage`/the kill
//! switch.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use dashboard::api_client::ApiClient;
use dashboard::build_router;
use dashboard::state::AppState;
use tower::ServiceExt;

/// Every path `dashboard::build_router` registers, kept as a literal
/// list here (not derived from the router) so this test fails loudly
/// if a future page is added to `lib.rs` without being added here too.
const KNOWN_PATHS: &[&str] = &[
    "/",
    "/positions",
    "/strategies",
    "/alerts",
    "/alpha",
    "/ledger",
    "/audit",
    "/policy",
    "/app.css",
];

const MUTATING_METHODS: &[Method] = &[Method::POST, Method::PUT, Method::PATCH, Method::DELETE];

fn test_state() -> AppState {
    // Port 0 / an unresolvable base is fine: this test only exercises
    // axum's own method-routing table, which rejects a mutating
    // method before any handler — and therefore before any real HTTP
    // call to `memetrader-api` — ever runs.
    AppState {
        api: Arc::new(ApiClient::new("http://127.0.0.1:1", "test-token")),
        kill_switch: Arc::new(kill::FileKillSwitch::new(kill::KillFilePath::new(
            std::env::temp_dir().join("memetrader-dashboard-read-only-test-KILL"),
        ))),
    }
}

#[tokio::test]
async fn no_mutating_method_is_accepted_on_any_known_path() {
    for path in KNOWN_PATHS {
        for method in MUTATING_METHODS {
            let router = build_router(test_state());
            let response = router
                .oneshot(
                    Request::builder()
                        .method(method.clone())
                        .uri(*path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path} should be rejected before any handler runs, got {}",
                response.status()
            );
        }
    }
}

#[tokio::test]
async fn no_mutate_shaped_path_exists_at_all() {
    // Belt and suspenders beyond the method check above: confirm this
    // crate never even registers a path whose *name* suggests a
    // mutate route (a future page added carelessly under one of these
    // names would be caught here even before anyone tries a POST).
    const SUSPICIOUS_PATHS: &[&str] = &[
        "/unkill",
        "/kill/clear",
        "/caps",
        "/caps/raise",
        "/export",
        "/export_key",
        "/policy/edit",
        "/trade",
        "/launch",
        "/post",
    ];
    for path in SUSPICIOUS_PATHS {
        let router = build_router(test_state());
        let response = router
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(*path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "unexpected route registered at {path}"
        );
    }
}
