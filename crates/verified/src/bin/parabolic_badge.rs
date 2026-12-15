//! `parabolic-badge`: build a builder's badge, or test the Earn payout
//! matcher against wallets (read-only mainnet).

use anyhow::Result;
use clap::{Parser, Subcommand};
use solana_sdk::pubkey::Pubkey;
use verified::badge::{build, BadgeInputs};
use verified::badge::PAYOUT_WINDOW_DAYS;
use verified::EarnPayoutVerifier;

#[derive(Parser)]
#[command(name = "parabolic-badge", about = "Parabolic badge v1 and Earn payout proof")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Badge JSON for a wallet: signed GitHub link, Earn wins, payouts.
    Badge {
        wallet: Pubkey,
        #[arg(long)]
        github: Option<String>,
        #[arg(long)]
        earn: Option<String>,
    },
    /// Match one Earn user's wins against each wallet's incoming
    /// transfers. Run on unrelated wallets it must find nothing.
    PayoutCheck {
        #[arg(long)]
        earn: String,
        /// Give up on one wallet after this many seconds (counted as
        /// failed, never as a match) and move to the next.
        #[arg(long, default_value_t = 300)]
        wallet_timeout_secs: u64,
        /// Silence the per-page progress lines on stderr.
        #[arg(long)]
        quiet: bool,
        wallets: Vec<Pubkey>,
    },
    /// Funding graph: who funded this wallet, who else they funded, and
    /// which of those launched coins (read-only mainnet).
    Funding {
        wallet: Pubkey,
        /// Days either side of the funding transfer to look for siblings.
        #[arg(long, default_value_t = 7)]
        window_days: i64,
    },
    /// The creator wallet of a pump.fun coin.
    Creator { mint: Pubkey },
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("parabolic-verified/0.1")
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("static client")
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let http = http();
    let mainnet = std::env::var("PARABOLIC_MAINNET_RPC_URL").unwrap_or_else(|_| "https://api.mainnet-beta.solana.com".into());
    match cli.cmd {
        Cmd::Badge { wallet, github, earn } => {
            let badge = build(&http, &mainnet, &wallet, github.as_deref(), earn.as_deref(), BadgeInputs::default()).await;
            println!("{}", serde_json::to_string_pretty(&badge)?);
        }
        Cmd::Funding { wallet, window_days } => {
            let src = verified::funding_graph::HistoryRpc::from_env();
            let cfg = verified::funding_graph::GraphConfig { window_secs: window_days * 86_400, ..Default::default() };
            let graph = verified::funding_graph::build(&src, &wallet, &cfg).await?;
            println!("{}", serde_json::to_string_pretty(&graph)?);
        }
        Cmd::Creator { mint } => {
            let pool = verified::funding_graph::HistoryRpc::from_env().archive;
            match verified::funding_graph::pump_creator(&pool, &mint).await? {
                Some(c) => println!("{c}"),
                None => anyhow::bail!("no pump.fun bonding curve for {mint}"),
            }
        }
        Cmd::PayoutCheck { earn, wallet_timeout_secs, quiet, wallets } => {
            let verifier = EarnPayoutVerifier::new(&mainnet, PAYOUT_WINDOW_DAYS).with_progress(!quiet);
            let user_id = verifier.user_id(&earn).await?;
            let wins = verifier.wins(&user_id).await?;
            eprintln!("[payout] {earn}: {} wins read once for {} wallets", wins.len(), wallets.len());
            let limit = std::time::Duration::from_secs(wallet_timeout_secs);
            let (mut matches, mut failed) = (0, 0);
            for (i, w) in wallets.iter().enumerate() {
                eprintln!("[payout] wallet {}/{}: {w}", i + 1, wallets.len());
                let started = std::time::Instant::now();
                match tokio::time::timeout(limit, verifier.verify_wins(&earn, &w.to_string(), &wins)).await {
                    Ok(Ok(r)) => {
                        matches += r.paid;
                        println!("{w}: wins={} paid={} ({}s)", r.wins.len(), r.paid, started.elapsed().as_secs());
                    }
                    Ok(Err(e)) => {
                        failed += 1;
                        println!("{w}: SCAN FAILED (not counted): {e}");
                    }
                    Err(_) => {
                        failed += 1;
                        println!("{w}: SCAN TIMED OUT after {wallet_timeout_secs}s (not counted)");
                    }
                }
            }
            println!("wallets={} scanned={} failed={failed} matches={matches}", wallets.len(), wallets.len() - failed);
        }
    }
    Ok(())
}
