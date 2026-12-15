//! `parabolic-mcp`: stdio MCP server for Claude Code.
//!
//! ```sh
//! claude mcp add parabolic -- parabolic-mcp
//! ```
//! Env: PARABOLIC_RPC_URL (default devnet), PARABOLIC_KEYPAIR (default
//! ~/.config/solana/id.json), PARABOLIC_API_URL (no default: there is no
//! owned domain yet; tools that need it fail with "set PARABOLIC_API_URL"
//! until it is).

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("PARABOLIC_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let ctx = parabolic_mcp::ctx::Ctx::from_env()?;
    parabolic_mcp::protocol::serve(ctx).await
}
