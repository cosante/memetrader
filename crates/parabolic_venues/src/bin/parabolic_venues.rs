//! `parabolic-venues`: venue links, public market data and the
//! market cross-check for a mint, read-only.
//!
//! ```sh
//! parabolic-venues links <MINT> [--pair P] [--devnet]
//! parabolic-venues check <MINT> [--dev D] [--alias A]... [--pool P]...
//! parabolic-venues recent-dbc [--no-onchain]
//! ```
//!
//! `recent-dbc`'s on-chain serial-dev check reads mainnet
//! (`PARABOLIC_MAINNET_RPC_URL`, default the public
//! `api.mainnet-beta.solana.com`); `--no-onchain` skips it and reports
//! only Jupiter's own `dev_mints` signal.

use anyhow::Result;
use clap::{Parser, Subcommand};
use parabolic_venues::{crosscheck, jupiter, links, serial_dev, Cluster};

/// Default public mainnet RPC for the `recent-dbc` on-chain serial-dev
/// check; same name and default every other live mainnet read in this
/// workspace uses (`crates/parabolic_mcp/src/builder.rs`,
/// `crates/verified/src/bin/parabolic_badge.rs`).
fn mainnet_pool() -> rpc::Pool {
    let url = std::env::var("PARABOLIC_MAINNET_RPC_URL")
        .unwrap_or_else(|_| "https://api.mainnet-beta.solana.com".into());
    rpc::Pool::new(vec![rpc::Endpoint::new("public-mainnet-beta", &url, None, rpc::RpcKind::PublicShared, 0)])
}

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Venue pages for a mint.
    Links {
        mint: String,
        #[arg(long)]
        pair: Option<String>,
        #[arg(long)]
        devnet: bool,
    },
    /// Jupiter + DexScreener vs what Parabolic expects.
    Check {
        mint: String,
        #[arg(long)]
        dev: Option<String>,
        #[arg(long = "alias")]
        aliases: Vec<String>,
        #[arg(long = "pool")]
        pools: Vec<String>,
    },
    /// Newest Meteora DBC (`met-dbc`) mints Jupiter sees, each with a
    /// serial-dev flag on its own dev wallet (Jupiter's own dev_mints
    /// count, plus a live mainnet check of that wallet's own pump.fun
    /// bonding-curve launches via `risk::serial_launch_gate`).
    RecentDbc {
        /// Skip the live on-chain check; Jupiter's own `dev_mints` signal only.
        #[arg(long)]
        no_onchain: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let http = parabolic_venues::http();
    let out = match Cli::parse().cmd {
        Cmd::Links { mint, pair, devnet } => serde_json::to_value(links::token_links(
            &mint,
            pair.as_deref(),
            if devnet { Cluster::Devnet } else { Cluster::Mainnet },
        ))?,
        Cmd::Check { mint, dev, aliases, pools } => {
            let exp = crosscheck::Expected { mint, dev, dev_aliases: aliases, pools };
            serde_json::to_value(crosscheck::run(&http, &exp).await?)?
        }
        Cmd::RecentDbc { no_onchain } => {
            let tokens = jupiter::recent(&http).await?;
            let rows = if no_onchain {
                serial_dev::jupiter_only(tokens)
            } else {
                let pool = mainnet_pool();
                serial_dev::watch(&pool, tokens, &risk::SerialLaunchConfig::default()).await
            };
            serde_json::to_value(rows)?
        }
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
