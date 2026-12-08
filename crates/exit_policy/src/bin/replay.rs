//! `exit-policy-replay`: runs [`exit_policy::policy::FlatTpStopPolicy`]
//! (the live TS bot's own thresholds) and
//! [`exit_policy::trailing::TrailingStopTimeDecayPolicy`] against real
//! price paths reconstructed for the bot's real closed, mint-tagged
//! trades, and prints the comparison
//! `research/exit-policy-replay-2026-12-06.md` is built from.
//!
//! ```sh
//! cargo run -p exit_policy --bin exit-policy-replay -- \
//!   --events-json data/signal/events.json \
//!   --wallet Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH
//! ```
//!
//! Real network calls only: public Solana RPC (`getTransaction`) and
//! DexScreener (`/latest/dex/tokens/{mint}`) — no key, never
//! CoinGecko/GeckoTerminal.

use clap::Parser;

use exit_policy::onchain::SolanaOnchainClient;
use exit_policy::policy::{ExitPolicy, FlatTpStopPolicy};
use exit_policy::price_source::DexScreenerClient;
use exit_policy::real_path::build_real_price_path;
use exit_policy::real_trades::load_real_closed_trades;
use exit_policy::replay::replay_policy;
use exit_policy::report::{aggregate, TradeReplayRow};
use exit_policy::trailing::TrailingStopTimeDecayPolicy;

#[derive(Parser, Debug)]
#[command(
    about = "Replays real closed memetrader trades against FlatTpStopPolicy and TrailingStopTimeDecayPolicy"
)]
struct Args {
    /// `data/signal/events.json` (the parsed `~/.padre-bot/bot.log`).
    #[arg(long, default_value = "data/signal/events.json")]
    events_json: String,
    /// The trading wallet's public key (not a secret) — used only to
    /// pick out *its* balance deltas in a public transaction, never to
    /// sign or send anything.
    #[arg(long, default_value = "Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH")]
    wallet: String,
    /// A public, keyless Solana RPC endpoint.
    #[arg(long, default_value = "https://api.mainnet-beta.solana.com")]
    rpc_url: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    let (trades, summary) = load_real_closed_trades(std::path::Path::new(&args.events_json))?;

    println!("loaded data/signal/events.json");
    println!(
        "real SELL lines: {} total, {} carry a mint, {} of those had no matching BUY/AUTO-BUY",
        summary.sell_events_total,
        summary.sell_events_with_mint,
        summary.sell_events_without_matching_buy
    );
    println!(
        "-> {} real closed, mint-tagged trades to attempt a price-path reconstruction for\n",
        trades.len()
    );

    let dex = DexScreenerClient::new();
    let onchain = SolanaOnchainClient::new(&args.rpc_url);

    let mut flat_outcomes = Vec::new();
    let mut trailing_outcomes = Vec::new();
    let mut rows: Vec<TradeReplayRow> = Vec::new();
    let mut unbuildable = 0usize;

    for trade in &trades {
        // A free public RPC endpoint rate-limits a tight burst of
        // real calls (confirmed live 2026-12-06); spacing trades out
        // avoids that without needing to skip or fabricate any trade's
        // data.
        tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
        let (path_opt, notes) = build_real_price_path(trade, &args.wallet, &dex, &onchain).await?;
        println!(
            "{:<12} mint={:<44} bot={:<8} x{:<6.2} onchain_buy_fill_sol={:?} onchain_sell_fill_sol={:?} onchain_check={:?} now_native_sol={:?} now_point={}",
            trade.symbol,
            trade.mint,
            trade.bot_exit_kind,
            trade.bot_realized_multiple,
            notes.buy_fill_price_sol,
            notes.sell_fill_price_sol,
            notes.onchain_realized_multiple_check,
            notes.now_price_native_sol,
            notes.now_point_included,
        );

        let Some(path) = path_opt else {
            unbuildable += 1;
            println!(
                "  -> no reconstructible on-chain entry fill, skipped (named, not invented)\n"
            );
            continue;
        };

        let mut flat = FlatTpStopPolicy::default();
        let flat_outcome = replay_policy(&mut flat, &path);
        let mut trailing = TrailingStopTimeDecayPolicy::default();
        let trailing_outcome = replay_policy(&mut trailing, &path);

        if let Some(o) = flat_outcome {
            flat_outcomes.push(o);
            rows.push(TradeReplayRow {
                symbol: trade.symbol.clone(),
                mint: trade.mint.clone(),
                bot_exit_kind: trade.bot_exit_kind.clone(),
                bot_realized_multiple: trade.bot_realized_multiple,
                points_considered: o.points_considered,
                policy_exit_reason: o.exit_reason,
                policy_realized_multiple: o.multiple_at_exit_or_last,
            });
        }
        if let Some(o) = trailing_outcome {
            trailing_outcomes.push(o);
        }

        println!(
            "  path points={} | flat_tp_stop -> {:?} | trailing_stop_time_decay -> {:?}\n",
            path.len(),
            flat_outcome.map(|o| (o.exit_reason, o.multiple_at_exit_or_last)),
            trailing_outcome.map(|o| (o.exit_reason, o.multiple_at_exit_or_last)),
        );
    }

    println!("== aggregate (n = real replayable trades only) ==");
    println!("unbuildable (no on-chain entry fill reconstructible): {unbuildable}");
    for (name, outcomes) in [
        (FlatTpStopPolicy::default().name(), &flat_outcomes),
        (
            TrailingStopTimeDecayPolicy::default().name(),
            &trailing_outcomes,
        ),
    ] {
        match aggregate(outcomes) {
            Some(stats) => println!(
                "{name:<28} n={:<3} win_rate={:<6} mean_realized_multiple={:.4}",
                stats.n,
                stats
                    .win_rate()
                    .map(|w| format!("{:.1}%", w * 100.0))
                    .unwrap_or_else(|| "n/a".to_string()),
                stats.mean_realized_multiple
            ),
            None => println!("{name:<28} n=0 — no number reported, none invented"),
        }
    }

    Ok(())
}
