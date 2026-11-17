//! HTTP server entry point. Binds `127.0.0.1` by default — per FP-35's
//! own purpose line, "not a public internet API by default" — on
//! `MEMETRADER_API_PORT` (default `8089`), or a full `host:port` via
//! `MEMETRADER_API_BIND`. `MEMETRADER_DB_PATH` (default
//! `./data/memetrader.redb`) and `MEMETRADER_POLICY_PATH` configure
//! state the same way every other binary in this workspace does.

use std::net::SocketAddr;

const DEFAULT_PORT: u16 = 8089;

#[tokio::main]
async fn main() {
    if let Err(err) = logredact::install(logredact::RedactConfig::default()) {
        eprintln!("memetrader-api: logging init failed: {err}");
    }

    let db_path = std::env::var("MEMETRADER_DB_PATH")
        .unwrap_or_else(|_| "./data/memetrader.redb".to_string());
    let state = match api::build_state(&db_path) {
        Ok(state) => state,
        Err(e) => {
            eprintln!("memetrader-api: {e}");
            std::process::exit(1);
        }
    };

    let bind = std::env::var("MEMETRADER_API_BIND").unwrap_or_else(|_| {
        let port = std::env::var("MEMETRADER_API_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);
        format!("127.0.0.1:{port}")
    });
    let addr: SocketAddr = match bind.parse() {
        Ok(addr) => addr,
        Err(e) => {
            eprintln!("memetrader-api: invalid MEMETRADER_API_BIND {bind:?}: {e}");
            std::process::exit(1);
        }
    };

    let router = api::build_router(std::sync::Arc::new(state));

    tracing::info!(%addr, "memetrader-api: listening (local agent token required on every /v1/* route)");
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("memetrader-api: could not bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = axum::serve(listener, router).await {
        eprintln!("memetrader-api: server exited with an error: {e}");
        std::process::exit(1);
    }
}
