//! Dashboard binary entry point. Binds `127.0.0.1` by default (see
//! `dashboard::auth::resolve_bind`) and, independently, refuses any
//! non-loopback peer unless the owner explicitly opts in via
//! `MEMETRADER_DASHBOARD_ALLOW_REMOTE=1` (see
//! `dashboard::auth::require_loopback_peer`) — belt and suspenders,
//! same reasoning as `crates/api`'s own binary, but doubled since this
//! page shows real P&L/strategy data a glance should never leak.
//!
//! Points at a `memetrader-api` via `MEMETRADER_DASHBOARD_API_BASE`
//! (default `http://127.0.0.1:8089`) and reuses that server's own
//! `MEMETRADER_API_TOKEN` — this binary never mints or stores a
//! separate credential.

use std::net::SocketAddr;

use dashboard::{auth, AppState};

#[tokio::main]
async fn main() {
    if let Err(err) = logredact::install(logredact::RedactConfig::default()) {
        eprintln!("memetrader-dashboard: logging init failed: {err}");
    }

    let state = AppState::from_env();
    let router = dashboard::build_router(state)
        .layer(axum::middleware::from_fn(auth::require_loopback_peer));

    let bind = auth::resolve_bind();
    let addr: SocketAddr = match bind.parse() {
        Ok(addr) => addr,
        Err(e) => {
            eprintln!(
                "memetrader-dashboard: invalid {} {bind:?}: {e}",
                auth::BIND_ENV
            );
            std::process::exit(1);
        }
    };

    if !addr.ip().is_loopback() && !auth::remote_access_allowed() {
        eprintln!(
            "memetrader-dashboard: refusing to bind non-loopback {addr} without {}=1",
            auth::ALLOW_REMOTE_ENV
        );
        std::process::exit(1);
    }

    tracing::info!(%addr, "memetrader-dashboard: listening (read-only, no mutate route exists)");
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("memetrader-dashboard: could not bind {addr}: {e}");
            std::process::exit(1);
        }
    };

    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    if let Err(e) = axum::serve(listener, service).await {
        eprintln!("memetrader-dashboard: server exited with an error: {e}");
        std::process::exit(1);
    }
}
