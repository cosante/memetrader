//! `memetrader-shadow`: the long-running shadow-mode binary.
//! Paper-only, forever, until stopped (SIGTERM/SIGINT) or
//! `--run-for-secs` elapses. See `crates/shadow/README.md` and
//! `ops/com.memetrader.shadow.plist` for the owner-facing runbook.

use std::time::Duration;

use clap::Parser;
use shadow::{ShadowConfig, ShadowEngine};

/// Everything the owner can override without rebuilding — matches
/// `ShadowConfig`'s own field defaults 1:1.
#[derive(Debug, Parser)]
#[command(
    name = "memetrader-shadow",
    about = "memetrader shadow (paper) trading engine — never signs, never sends a real transaction"
)]
struct Args {
    /// Public Solana RPC endpoint for the `risk` safety gates and the
    /// pump.fun on-chain read.
    #[arg(
        long,
        env = "MEMETRADER_SHADOW_RPC_URL",
        default_value = "https://api.mainnet-beta.solana.com"
    )]
    rpc_url: String,

    #[arg(long, default_value_t = 300)]
    scan_interval_secs: u64,

    #[arg(long, default_value_t = 30)]
    mark_interval_secs: u64,

    #[arg(long, default_value_t = 6)]
    max_open_positions: usize,

    #[arg(long, default_value_t = 20.0)]
    position_size_usd: f64,

    #[arg(long, default_value = "data/shadow")]
    data_dir: String,

    /// Run for this many seconds then exit cleanly instead of running
    /// forever. Used for the 10-minute live proof run (and by
    /// anything else that wants a bounded run); omit for the real
    /// launchd-managed, always-on process.
    #[arg(long)]
    run_for_secs: Option<u64>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let config = ShadowConfig {
        rpc_http_url: args.rpc_url,
        scan_interval: Duration::from_secs(args.scan_interval_secs),
        mark_interval: Duration::from_secs(args.mark_interval_secs),
        max_open_positions: args.max_open_positions,
        position_size_usd: args.position_size_usd,
        data_dir: std::path::PathBuf::from(args.data_dir),
        ..ShadowConfig::default()
    };

    let mut engine = match ShadowEngine::new(config) {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(error = %e, "failed to build shadow engine");
            std::process::exit(1);
        }
    };

    tracing::info!("memetrader-shadow starting, paper mode only, never sends a real transaction");

    let result = match args.run_for_secs {
        Some(secs) => engine.run_for(Duration::from_secs(secs)).await,
        None => {
            // Run until a shutdown signal arrives (launchd sends
            // SIGTERM on unload/stop). `run_forever` itself never
            // returns Ok on its own; the real exit path here is
            // `select!` returning the moment a signal fires.
            tokio::select! {
                res = engine.run_forever() => res,
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("received shutdown signal, exiting cleanly");
                    Ok(())
                }
            }
        }
    };

    if let Err(e) = result {
        tracing::error!(error = %e, "shadow engine stopped with an error");
        std::process::exit(1);
    }
    tracing::info!(
        open_positions = engine.open_position_count(),
        "memetrader-shadow exiting"
    );
}
