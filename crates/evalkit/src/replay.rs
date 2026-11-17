//! Backtester: replays a fixed, recorded sequence of ticks through one
//! strategy using `papertrade`'s own fill-simulation engine — the exact
//! same cost model and accounting paper trading uses live, so a backtest
//! and a live paper run are never scored by two different yardsticks.

use chrono::{DateTime, Utc};
use papertrade::{CostModel, MarketTick, PaperEngine, Strategy, StrategyAction};
use rand::rngs::StdRng;
use rand::SeedableRng;
use types::{PnlSnapshot, UsdMicros, Venue};

use crate::error::EvalResult;

/// Everything the leaderboard needs out of one backtest run.
#[derive(Debug, Clone)]
pub struct BacktestReport {
    pub strategy_name: String,
    pub starting_cash_usd: f64,
    pub ticks_processed: u64,
    pub ending_equity_usd: f64,
    pub pnl: PnlSnapshot,
    /// `(timestamp, equity_usd)` sampled after every tick, used by
    /// `metrics::compute` for drawdown and the Sharpe-like ratio.
    pub equity_curve: Vec<(DateTime<Utc>, f64)>,
    /// Number of landed fills (buys + sells), used as the leaderboard's
    /// trade-count column.
    pub trade_count: u64,
    /// Net-of-cost realized P&L of each individual sell, in the order it
    /// happened. Used by [`crate::metrics`] to compute win rate.
    pub realized_trades_usd_micros: Vec<UsdMicros>,
}

/// Adapts a boxed, type-erased [`Strategy`] so it can be handed to the
/// generic [`PaperEngine<S>`] — the engine itself stays monomorphic per
/// run, but the backtester can swap in any strategy at runtime.
struct BoxedStrategy(Box<dyn Strategy>);

impl Strategy for BoxedStrategy {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn on_tick(&mut self, tick: &MarketTick, account: &papertrade::AccountView) -> StrategyAction {
        self.0.on_tick(tick, account)
    }
}

/// Replays `ticks`, in order, through `strategy`, starting with
/// `starting_cash` on `venue` and charging `cost_model` on every fill.
/// `seed` makes the failed-tx/slippage randomness reproducible run to
/// run, so re-running the same backtest gives the same number.
pub fn run_backtest(
    strategy: Box<dyn Strategy>,
    ticks: &[MarketTick],
    venue: Venue,
    starting_cash: UsdMicros,
    cost_model: CostModel,
    seed: u64,
) -> EvalResult<BacktestReport> {
    let strategy_name = strategy.name().to_string();
    let mut engine = PaperEngine::with_rng(
        BoxedStrategy(strategy),
        venue,
        starting_cash,
        cost_model,
        StdRng::seed_from_u64(seed),
    );

    for tick in ticks {
        engine.process_tick(tick)?;
    }

    let last_price_usd = ticks.last().map(|t| t.price_usd).unwrap_or(0.0);
    let pnl = engine.pnl_snapshot(last_price_usd)?;
    let ending_equity_usd = engine.account().equity_usd(last_price_usd);
    let trade_count = engine.account().fills.len() as u64;

    Ok(BacktestReport {
        strategy_name,
        starting_cash_usd: starting_cash.as_usd(),
        ticks_processed: engine.ticks_processed(),
        ending_equity_usd,
        pnl,
        equity_curve: engine.account().equity_curve.clone(),
        trade_count,
        realized_trades_usd_micros: engine.account().realized_trades_usd_micros.clone(),
    })
}

/// A walk-forward style check used by [`crate::metrics`] callers: given a
/// full tick series and a fraction (0-1) marking where the "train" window
/// ends, returns the `(train, test)` split so a caller can confirm a
/// strategy was never evaluated on data it could see during fitting. This
/// crate's own two baseline strategies carry no fitted state (no lookback
/// parameter tuned on the test half), so this split is provided for
/// future stateful strategies rather than exercised by the baselines.
pub fn walk_forward_split(
    ticks: &[MarketTick],
    train_fraction: f64,
) -> (&[MarketTick], &[MarketTick]) {
    let fraction = train_fraction.clamp(0.0, 1.0);
    let split_at = ((ticks.len() as f64) * fraction).round() as usize;
    let split_at = split_at.min(ticks.len());
    ticks.split_at(split_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use papertrade::AccountView;

    struct AlwaysHold;
    impl Strategy for AlwaysHold {
        fn name(&self) -> &str {
            "always_hold"
        }
        fn on_tick(&mut self, _tick: &MarketTick, _account: &AccountView) -> StrategyAction {
            StrategyAction::Hold
        }
    }

    fn fixture_ticks(mint: &str, prices: &[f64]) -> Vec<MarketTick> {
        let base = Utc::now();
        prices
            .iter()
            .enumerate()
            .map(|(i, p)| MarketTick {
                mint: mint.to_string(),
                price_usd: *p,
                observed_at: base + chrono::Duration::seconds(i as i64),
            })
            .collect()
    }

    #[test]
    fn a_zero_edge_strategy_is_not_profitable_after_costs() {
        let mint = solana_pubkey::Pubkey::new_unique().to_string();
        // Flat price throughout: any strategy that still trades (not
        // `AlwaysHold`) must lose to fees/slippage/tips — proven in
        // `metrics.rs`'s baseline-strategy tests. Here we prove the
        // trivial case: holding the whole time costs nothing and earns
        // nothing.
        let ticks = fixture_ticks(&mint, &[1.0; 20]);
        let report = run_backtest(
            Box::new(AlwaysHold),
            &ticks,
            Venue::Jupiter,
            UsdMicros::from_usd(1_000.0).unwrap(),
            CostModel::conservative_default(),
            7,
        )
        .unwrap();
        assert_eq!(report.trade_count, 0);
        assert_eq!(report.ending_equity_usd, 1_000.0);
        assert_eq!(report.ticks_processed, 20);
    }

    #[test]
    fn walk_forward_does_not_leak_the_test_window_into_train() {
        let mint = solana_pubkey::Pubkey::new_unique().to_string();
        let ticks = fixture_ticks(
            &mint,
            &(0..100).map(|i| 1.0 + i as f64 * 0.01).collect::<Vec<_>>(),
        );
        let (train, test) = walk_forward_split(&ticks, 0.7);
        assert_eq!(train.len(), 70);
        assert_eq!(test.len(), 30);
        // No overlap: the last train timestamp must be strictly before
        // the first test timestamp.
        assert!(train.last().unwrap().observed_at < test.first().unwrap().observed_at);
    }
}
