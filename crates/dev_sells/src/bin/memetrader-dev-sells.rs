//! `memetrader-dev-sells --wallet W --mint M (--tx-file F ... | --rpc)`
//!
//! Prints a JSON `SellReport`: did `W` sell `M` on pump.fun or Raydium
//! CP-Swap. Read-only. With `--inbox`, also appends each sell to the
//! alerts inbox. Exit code 3 when a sell was found, 0 when none.

use std::path::PathBuf;
use std::str::FromStr;

use clap::Parser;
use solana_sdk::pubkey::Pubkey;

use dev_sells::rpc::{ReadOnlyRpc, RPC_URL_ENV};
use dev_sells::{inbox, report, DecodedTx};

#[derive(Debug, Parser)]
#[command(about = "Did this wallet sell this mint? (read-only)")]
struct Args {
    #[arg(long)]
    wallet: String,
    #[arg(long)]
    mint: String,
    /// getTransaction JSON files (bare result or full RPC envelope).
    #[arg(long = "tx-file")]
    tx_files: Vec<PathBuf>,
    /// Fetch the wallet's recent transactions from the RPC in
    /// MEMETRADER_RPC_URL (read-only methods only).
    #[arg(long, default_value_t = false)]
    rpc: bool,
    /// How many of the wallet's newest signatures to read with --rpc.
    #[arg(long, default_value_t = 200)]
    limit: usize,
    /// Append each sell to this alerts inbox file.
    #[arg(long)]
    inbox: Option<PathBuf>,
    /// Mark inbox lines public (default: owner only).
    #[arg(long, default_value_t = false)]
    public: bool,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let code = match run(args).await {
        Ok(sold) => {
            if sold {
                3
            } else {
                0
            }
        }
        Err(e) => {
            eprintln!("memetrader-dev-sells: {e}");
            1
        }
    };
    std::process::exit(code);
}

async fn run(args: Args) -> Result<bool, String> {
    let wallet = Pubkey::from_str(&args.wallet).map_err(|e| format!("--wallet: {e}"))?;
    let mint = Pubkey::from_str(&args.mint).map_err(|e| format!("--mint: {e}"))?;
    let mut txs = Vec::new();
    let mut unreadable = Vec::new();

    for f in &args.tx_files {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", f.display()))?;
        match DecodedTx::from_json(&v) {
            Ok(tx) => txs.push(tx),
            Err(e) => unreadable.push((f.display().to_string(), e.to_string())),
        }
    }
    if args.rpc {
        let url = std::env::var(RPC_URL_ENV).map_err(|_| format!("--rpc needs {RPC_URL_ENV}"))?;
        let rpc = ReadOnlyRpc::new(url).map_err(|e| e.to_string())?;
        let sigs = rpc
            .signatures(&args.wallet, args.limit)
            .await
            .map_err(|e| e.to_string())?;
        for sig in sigs {
            match rpc.transaction(&sig).await {
                Ok(tx) => txs.push(tx),
                Err(e) => unreadable.push((sig, e.to_string())),
            }
        }
    }
    if txs.is_empty() && unreadable.is_empty() {
        return Err("give --tx-file or --rpc".into());
    }

    let rep = report(&wallet, &mint, &txs, unreadable).map_err(|e| e.to_string())?;
    if let Some(path) = &args.inbox {
        inbox::append(path, &inbox::inbox_lines(&rep, args.public)).map_err(|e| e.to_string())?;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
    );
    Ok(rep.sold)
}
