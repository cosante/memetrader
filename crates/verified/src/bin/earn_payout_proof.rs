//! `earn-payout-proof` (MEM-13): match a Superteam Earn talent's public
//! wins to the on-chain prize payouts in a wallet, and save the report.
//!
//! ```sh
//! cargo run -p verified --bin earn-payout-proof -- \
//!     --username scriptscrypt --wallet <WALLET>
//! ```
//! RPC: `--rpc`, else `RPC_URL_PRIMARY`, else public mainnet.

use anyhow::Context;
use clap::Parser;
use verified::earn_payout::{
    EarnPayoutVerifier, PayoutKind, ProofStatus, DEFAULT_RPC, DEFAULT_WINDOW_DAYS,
};

#[derive(Parser, Debug)]
#[command(
    name = "earn-payout-proof",
    about = "Superteam Earn wins -> on-chain payout proof"
)]
struct Args {
    #[arg(long)]
    username: String,
    /// Wallet the dev controls (proven by signature in the badge flow).
    #[arg(long)]
    wallet: String,
    #[arg(long)]
    rpc: Option<String>,
    #[arg(long, default_value_t = DEFAULT_WINDOW_DAYS)]
    window_days: i64,
    #[arg(long, default_value = "data/verified")]
    out_dir: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let rpc = args
        .rpc
        .or_else(|| std::env::var("RPC_URL_PRIMARY").ok())
        .unwrap_or_else(|| DEFAULT_RPC.to_string());
    let verifier = EarnPayoutVerifier::new(rpc, args.window_days);
    let report = verifier
        .verify(&args.username, &args.wallet)
        .await
        .with_context(|| format!("verifying {}", args.username))?;

    for p in &report.wins {
        let mark = match p.status {
            ProofStatus::Paid => "PAID",
            ProofStatus::NotFound => "not found",
            ProofStatus::Unsupported => "unsupported",
        };
        let tx = p
            .payout
            .as_ref()
            .map(|m| m.solscan_url.as_str())
            .unwrap_or("-");
        println!(
            "{mark:<11} #{} {} {} {} ({}) {tx}",
            p.win.position,
            p.win.amount,
            p.win.token,
            p.win.listing_slug,
            match (p.win.kind, p.win.foundation_paid) {
                (PayoutKind::Grant, _) => "grant",
                (PayoutKind::Prize, true) => "foundation",
                (PayoutKind::Prize, false) => "sponsor",
            }
        );
    }
    println!(
        "{} of {} wins proven on-chain",
        report.paid,
        report.wins.len()
    );

    std::fs::create_dir_all(&args.out_dir)?;
    let path = format!(
        "{}/earn-payout-{}-{}.json",
        args.out_dir,
        report.checked_at.format("%Y%m%dT%H%M%SZ"),
        args.username
    );
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    println!("saved {path}");
    Ok(())
}
