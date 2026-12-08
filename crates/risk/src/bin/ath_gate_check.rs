//! Standalone binary: runs `risk::ath_gate::check` for real, live, against
//! the real CoinGecko API — the Long Tail hackathon Trading-track proof
//! that this crate's gate actually calls CoinGecko, not a fixture.
//!
//! ```sh
//! cargo run -p risk --bin ath-gate-check
//! cargo run -p risk --bin ath-gate-check -- DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263
//! ```
//!
//! With no argument, checks two well-known, CoinGecko-listed Solana
//! meme-coin mint addresses (BONK, dogwifhat) so the live run always has
//! at least one real, non-empty result to show even if a given mint has
//! since been delisted. `COINGECKO_API_KEY` is read automatically if set
//! (see `gecko_analytics::GeckoClient`); this gate's own endpoint,
//! `/coins/{platform}/contract/{address}`, is genuinely keyless either
//! way.

use gecko_analytics::GeckoClient;
use risk::{ath_gate, RiskFlag};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct MintResult {
    mint: String,
    looked_up: bool,
    current_price_usd: Option<f64>,
    ath_usd: Option<f64>,
    pct_of_ath: Option<f64>,
    flags: Vec<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mints = if args.is_empty() {
        vec![
            // BONK
            "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263".to_string(),
            // dogwifhat (WIF)
            "EKpQGSJtjMFqKZ9KQanSqYXRcF8fBopzLHYxdM65zcjm".to_string(),
        ]
    } else {
        args
    };

    let client = GeckoClient::new();
    eprintln!(
        "ath-gate-check: COINGECKO_API_KEY set = {} (this endpoint is keyless either way)",
        client.has_api_key()
    );

    let mut results = Vec::with_capacity(mints.len());
    for mint in &mints {
        let (view, flags) = ath_gate::check(&client, mint).await;
        let flag_names: Vec<String> = flags
            .iter()
            .map(|f| match f {
                RiskFlag::FarBelowAth { pct_of_ath_bps } => {
                    format!("far_below_ath(pct_of_ath_bps={pct_of_ath_bps})")
                }
                other => format!("{other:?}"),
            })
            .collect();
        match &view {
            Some(v) => eprintln!(
                "{mint}: current=${:.8} ath=${:.8} pct_of_ath={:.2}% flags={:?}",
                v.current_price_usd, v.ath_usd, v.pct_of_ath, flag_names
            ),
            None => eprintln!(
                "{mint}: no CoinGecko listing found (or lookup failed) — see stderr warning above"
            ),
        }
        results.push(MintResult {
            mint: mint.clone(),
            looked_up: view.is_some(),
            current_price_usd: view.map(|v| v.current_price_usd),
            ath_usd: view.map(|v| v.ath_usd),
            pct_of_ath: view.map(|v| v.pct_of_ath),
            flags: flag_names,
        });
    }

    let out_dir = "data/risk-ath-gate";
    std::fs::create_dir_all(out_dir)?;
    let out_path = format!(
        "{out_dir}/run-{}.json",
        chrono::Utc::now().format("%Y%m%dT%H%M%SZ")
    );
    std::fs::write(&out_path, serde_json::to_string_pretty(&results)?)?;
    eprintln!("wrote {out_path}");

    Ok(())
}
