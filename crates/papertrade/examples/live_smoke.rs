//! Read-only live smoke test. Polls the real, public, keyless Jupiter
//! price API for a well-known mint every few seconds for a short window
//! and runs a trivial strategy against the paper engine — proves the
//! whole read path (public HTTP -> tick -> strategy -> simulated fill ->
//! P&L) actually works against live data, not just fixtures.
//!
//! Never signs, never sends, never touches a key. Run with:
//!   cargo run -p papertrade --example live_smoke
//!
//! Optional env vars: `LIVE_SMOKE_MINT` (default: wrapped SOL),
//! `LIVE_SMOKE_TICKS` (default: 10), `LIVE_SMOKE_INTERVAL_SECS` (default: 15).

use std::time::Duration;

use chrono::Utc;
use papertrade::{AccountView, CostModel, MarketTick, PaperEngine, Strategy, StrategyAction};
use types::{UsdMicros, Venue};

/// Buys a small fixed fraction of cash the first time price rises versus
/// the previous tick, otherwise holds. Deliberately simple — this is a
/// smoke test for the plumbing, not a strategy worth trading.
struct NaiveMomentum {
    last_price_usd: Option<f64>,
}

impl Strategy for NaiveMomentum {
    fn name(&self) -> &str {
        "naive_momentum_smoke"
    }

    fn on_tick(&mut self, tick: &MarketTick, account: &AccountView) -> StrategyAction {
        let action = match self.last_price_usd {
            Some(prev) if tick.price_usd > prev && account.position_token_amount == 0 => {
                StrategyAction::Buy {
                    fraction_of_cash: 0.1,
                }
            }
            Some(prev) if tick.price_usd < prev && account.position_token_amount > 0 => {
                StrategyAction::Sell {
                    fraction_of_position: 1.0,
                }
            }
            _ => StrategyAction::Hold,
        };
        self.last_price_usd = Some(tick.price_usd);
        action
    }
}

#[tokio::main]
async fn main() {
    let mint = std::env::var("LIVE_SMOKE_MINT")
        .unwrap_or_else(|_| "So11111111111111111111111111111111111111112".to_string());
    let num_ticks: u32 = std::env::var("LIVE_SMOKE_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    let interval_secs: u64 = std::env::var("LIVE_SMOKE_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15);

    let feed = papertrade::JupiterPriceFeed::new();
    let mut engine = PaperEngine::new(
        NaiveMomentum {
            last_price_usd: None,
        },
        Venue::Jupiter,
        UsdMicros::from_usd(1_000.0).expect("valid starting cash"),
        CostModel::conservative_default(),
    );

    println!(
        "papertrade live smoke: mint={mint} ticks={num_ticks} interval={interval_secs}s \
         (read-only, no keys, no sends)"
    );

    let mut last_price_usd = 0.0_f64;
    for i in 0..num_ticks {
        match feed.fetch(&mint).await {
            Ok(tick) => {
                last_price_usd = tick.price_usd;
                if let Err(e) = engine.process_tick(&tick) {
                    eprintln!("tick {i}: engine error: {e}");
                    continue;
                }
                let equity = engine.account().equity_usd(tick.price_usd);
                println!(
                    "tick {i}: price=${:.6} cash=${:.2} position_tokens={} equity=${:.2}",
                    tick.price_usd,
                    engine.account().cash_usd_micros().as_usd(),
                    engine.account().open_position_token_amount(),
                    equity
                );
            }
            Err(e) => eprintln!("tick {i}: feed error: {e}"),
        }
        if i + 1 < num_ticks {
            tokio::time::sleep(Duration::from_secs(interval_secs)).await;
        }
    }

    let snapshot = engine
        .pnl_snapshot(last_price_usd)
        .expect("pnl snapshot should compute");
    println!(
        "final: ticks_processed={} realized=${:.4} unrealized=${:.4} fees=${:.4} tips=${:.4} \
         failed_tx_cost=${:.4} fills={} as_of={}",
        engine.ticks_processed(),
        snapshot.realized_usd_micros.as_usd(),
        snapshot.unrealized_usd_micros.as_usd(),
        snapshot.fees_usd_micros.as_usd(),
        snapshot.tips_usd_micros.as_usd(),
        snapshot.failed_tx_cost_usd_micros.as_usd(),
        snapshot.fill_count,
        Utc::now(),
    );
}
