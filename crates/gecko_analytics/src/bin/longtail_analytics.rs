//! Standalone binary: calls real, live CoinGecko data, scores every
//! pool/coin returned, and writes a markdown + JSON report under
//! `data/gecko-analytics/`. One command, no key required:
//!
//! ```sh
//! cargo run -p gecko_analytics --bin longtail_analytics
//! cargo run -p gecko_analytics --bin longtail_analytics -- --network solana --page 2
//! ```
//!
//! Tries CoinGecko's Onchain DEX trending-pools data first (richer:
//! real liquidity, buyer/seller counts, price-change windows) — this
//! needs `COINGECKO_API_KEY` (see README.md). With no key, or if that
//! call fails for any reason, it falls back automatically to the
//! genuinely keyless `/coins/markets` path, ordered smallest-market-cap
//! first within a Solana meme-coin category — the real long tail by
//! market cap. Either way the command reports real, live numbers and
//! says plainly which source it used.

use clap::Parser;
use gecko_analytics::{
    CoinMarketLongTailReport, CoinMarketSnapshot, GeckoClient, LongTailCoinScore, LongTailReport,
    LongTailScore, PoolSnapshot,
};

#[derive(Parser, Debug)]
#[command(
    name = "longtail-analytics",
    about = "Long-tail risk analytics on live CoinGecko data (Onchain DEX pools, or a keyless coins/markets fallback)"
)]
struct Args {
    /// CoinGecko Onchain DEX network slug, e.g. "solana".
    #[arg(long, default_value = "solana")]
    network: String,

    /// Page of the trending_pools endpoint (only used with an API key).
    #[arg(long, default_value_t = 1)]
    page: u32,

    /// CoinGecko coin category for the keyless fallback.
    #[arg(long, default_value = "solana-meme-coins")]
    category: String,

    /// Directory to write the markdown + JSON report into.
    #[arg(long, default_value = "data/gecko-analytics")]
    out_dir: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let client = GeckoClient::new();
    std::fs::create_dir_all(&args.out_dir)?;

    if client.has_api_key() {
        eprintln!(
            "COINGECKO_API_KEY set — trying live Onchain DEX trending pools: network={} page={}",
            args.network, args.page
        );
        match client.trending_pools(&args.network, args.page).await {
            Ok(body) => {
                let pools = PoolSnapshot::from_response(&body);
                let scores: Vec<LongTailScore> = pools.iter().map(LongTailScore::compute).collect();
                let report =
                    LongTailReport::build(&args.network, "coingecko-onchain-dex-live", scores);
                write_report(
                    &args.out_dir,
                    &format!("{}-trending-pools", args.network),
                    &report.render_markdown(),
                    &report.render_json()?,
                )?;
                println!(
                    "source: onchain-dex-pools. {} pools scored, top composite risk: {:.3} ({})",
                    report.pools_scored,
                    report
                        .scores
                        .first()
                        .and_then(|s| s.composite)
                        .unwrap_or(0.0),
                    report
                        .scores
                        .first()
                        .map(|s| s.pool_name.as_str())
                        .unwrap_or("n/a"),
                );
                return Ok(());
            }
            Err(e) => {
                eprintln!(
                    "onchain trending_pools call failed ({e}); falling back to /coins/markets"
                );
            }
        }
    } else {
        eprintln!(
            "no COINGECKO_API_KEY set — onchain trending-pools needs one (see README.md); \
             using the keyless /coins/markets fallback directly"
        );
    }

    eprintln!(
        "fetching live CoinGecko /coins/markets (keyless): category={} order=market_cap_asc",
        args.category
    );
    let body = client
        .coin_markets(&args.category, "market_cap_asc", 100)
        .await?;
    let coins = CoinMarketSnapshot::from_response(&body);
    eprintln!("parsed {} coins from the live response", coins.len());

    let scores: Vec<LongTailCoinScore> = coins.iter().map(LongTailCoinScore::compute).collect();
    let report =
        CoinMarketLongTailReport::build(&args.category, "coingecko-coins-markets-live", scores);
    write_report(
        &args.out_dir,
        &format!("{}-coins-markets", args.category),
        &report.render_markdown(),
        &report.render_json()?,
    )?;
    println!(
        "source: coins-markets. {} coins scored, top composite risk: {:.3} ({})",
        report.coins_scored,
        report
            .scores
            .first()
            .and_then(|s| s.composite)
            .unwrap_or(0.0),
        report
            .scores
            .first()
            .map(|s| s.name.as_str())
            .unwrap_or("n/a"),
    );
    Ok(())
}

fn write_report(out_dir: &str, stem: &str, markdown: &str, json: &str) -> anyhow::Result<()> {
    let md_path = format!("{out_dir}/{stem}.md");
    let json_path = format!("{out_dir}/{stem}.json");
    std::fs::write(&md_path, markdown)?;
    std::fs::write(&json_path, json)?;
    println!("wrote {md_path}");
    println!("wrote {json_path}");
    Ok(())
}
