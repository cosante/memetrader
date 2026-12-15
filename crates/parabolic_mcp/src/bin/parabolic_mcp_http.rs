//! `parabolic-mcp-http`: the same 48 Parabolic MCP tools as `parabolic-mcp`,
//! served over Streamable HTTP (MCP spec 2025-06-18) instead of stdio, for
//! a remote client — a Claude custom connector, a ChatGPT Apps SDK app, or
//! `npx @modelcontextprotocol/inspector`.
//!
//! ```sh
//! cargo run -p parabolic_mcp --bin parabolic_mcp_http -- --listen 127.0.0.1:8793
//! ```
//! (`parabolic-mcp` and `parabolic-admin`, this crate's other two bins,
//! use hyphenated names; this one keeps the crate's own underscore
//! spelling so `--bin parabolic_mcp_http` is exact.)
//!
//! Env: the same as `parabolic-mcp` (PARABOLIC_RPC_URL, PARABOLIC_KEYPAIR,
//! PARABOLIC_API_URL, PARABOLIC_DBC_CONFIG), plus `PARABOLIC_MCP_TOKEN`: a
//! bearer token every request's `Authorization: Bearer <token>` header
//! must match. Unset, the server runs with no auth (fine on loopback
//! during development; set it before this has a public URL). This token
//! is an OAuth-ready placeholder, not real OAuth — see
//! `apps/parabolic/README.md`.

use std::net::SocketAddr;

use anyhow::Result;
use clap::Parser;
use parabolic_mcp::transport_http::{router, HttpState};

#[derive(Parser, Debug)]
#[command(
    name = "parabolic-mcp-http",
    about = "Parabolic's MCP tools over Streamable HTTP"
)]
struct Args {
    /// Loopback by default; put a real listener/TLS terminator in front
    /// to expose it (there is no owned domain yet — see README.md).
    #[arg(long, default_value = "127.0.0.1:8793")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("PARABOLIC_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let ctx = parabolic_mcp::ctx::Ctx::from_env()?;
    let app = router(HttpState::new(ctx));
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!(addr = %args.listen, "parabolic-mcp-http listening on POST/GET/DELETE /mcp");
    axum::serve(listener, app).await?;
    Ok(())
}
