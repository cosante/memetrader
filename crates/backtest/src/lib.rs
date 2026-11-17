//! `backtest`: replay and backtest of strategies and alphas on stored
//! or fixture ticks, fee-aware. A research tool; not a reason to delay
//! the full product build.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-32-backtest.md` for the
//! full spec this crate implements, and `plans/memetrader.md`'s
//! 2026-11-17 design note for why `walk.rs` re-exports `walkfwd`
//! instead of defining its own `WalkForward`.
//!
//! **No real send, no key, no signing anywhere in this crate.** Every
//! replay here only ever reads ticks and runs `strategy::Strategy`'s
//! own `evaluate` against a context built from paper-only fixtures
//! (`positions::DefaultPositionManager`, `portfolio::DefaultPortfolio`)
//! — never a live RPC, never a real position book.

#![forbid(unsafe_code)]

mod cost;
mod error;
mod paper;
mod report;
mod walk;

pub use cost::CostModel;
pub use error::{BacktestError, BacktestResult};
pub use paper::PaperLedger;
pub use report::BacktestReport;
pub use walk::{Fold, WalkForward};

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{Mint, Mode, Side, UsdMicros};

/// One observed price point for a mint — the public-shaped tick this
/// crate's own fixture and any future `storage`-backed tick export
/// both use.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    pub mint: Mint,
    pub price_usd: f64,
    pub observed_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct RawTickLine {
    mint: String,
    price_usd: f64,
    observed_at: DateTime<Utc>,
}

/// Loads ticks from a JSONL fixture (one `RawTickLine`-shaped JSON
/// object per line, blank lines skipped) — see `testdata/ticks_small.jsonl`.
pub fn load_ticks_jsonl(path: impl AsRef<Path>) -> BacktestResult<Vec<Tick>> {
    let path = path.as_ref();
    let file = std::fs::File::open(path).map_err(|e| BacktestError::FixtureIo {
        path: path.display().to_string(),
        detail: e.to_string(),
    })?;

    let mut ticks = Vec::new();
    for (idx, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|e| BacktestError::FixtureIo {
            path: path.display().to_string(),
            detail: e.to_string(),
        })?;
        if line.trim().is_empty() {
            continue;
        }

        let raw: RawTickLine =
            serde_json::from_str(&line).map_err(|e| BacktestError::FixtureParse {
                line: idx + 1,
                detail: e.to_string(),
            })?;
        let mint: Mint = raw.mint.parse().map_err(|_| BacktestError::FixtureParse {
            line: idx + 1,
            detail: "mint is not a valid base58 pubkey".to_string(),
        })?;

        ticks.push(Tick {
            mint,
            price_usd: raw.price_usd,
            observed_at: raw.observed_at,
        });
    }

    Ok(ticks)
}

/// Decides a side for the next trade given every tick observed so far
/// (oldest first, the slice's own last element is "now"). `None` means
/// "no trade this bar". Implemented by [`EngineReplay`] (the real
/// `strategy::Strategy`-backed adapter) and by any simple fixture
/// decision rule a test wants to hand-write.
pub trait Replay: Send + Sync {
    fn decide(&self, history: &[Tick]) -> Option<Side>;
}

/// Runs one [`Replay`] over `ticks`, fee-aware via `cost_model`, and
/// reports the result. Implemented by [`DefaultBacktester`].
pub trait Backtester: Send + Sync {
    fn run(
        &self,
        ticks: &[Tick],
        replay: &dyn Replay,
        cost_model: &CostModel,
    ) -> BacktestResult<BacktestReport>;
}

/// The one real [`Backtester`]: for each bar with a real next tick to
/// mark against, asks `replay` for a side; `Some` records one more
/// cost-adjusted trade return in a [`PaperLedger`], `None` records
/// nothing (a flat bar is never a fantasy fill).
#[derive(Default)]
pub struct DefaultBacktester;

impl Backtester for DefaultBacktester {
    fn run(
        &self,
        ticks: &[Tick],
        replay: &dyn Replay,
        cost_model: &CostModel,
    ) -> BacktestResult<BacktestReport> {
        if ticks.len() < 2 {
            return Ok(BacktestReport::from_trade_returns(&[]));
        }

        let mut ledger = PaperLedger::new();
        for i in 0..ticks.len() - 1 {
            let history = &ticks[..=i];
            let Some(side) = replay.decide(history) else {
                continue;
            };
            let current = ticks[i].price_usd;
            let next = ticks[i + 1].price_usd;
            if current <= 0.0 {
                continue;
            }

            let raw_return = match side {
                Side::Buy | Side::Long => (next - current) / current,
                Side::Sell | Side::Short => (current - next) / current,
            };
            ledger.record(raw_return, cost_model);
        }

        tracing::info!(
            trades = ledger.trade_returns().len(),
            "backtest: replay complete"
        );

        Ok(ledger.report())
    }
}

/// A real `strategy::Strategy`-backed [`Replay`]: builds a minimal,
/// paper-only `strategy::StrategyContext` per bar (its own fresh
/// `positions::DefaultPositionManager`/`portfolio::DefaultPortfolio`/
/// `policy::Policy` fixtures — the same pattern `strategy`'s own test
/// fixtures use, reproduced here since this is a different crate) and
/// calls the wrapped strategy's real `evaluate`. This is what makes
/// this crate's replay a replay "through the engine", not just a
/// hand-rolled price rule.
pub struct EngineReplay {
    pub strategy: Arc<dyn strategy::Strategy>,
    pub mint: Mint,
    pub engine_config: strategy::EngineConfig,
}

impl Replay for EngineReplay {
    fn decide(&self, history: &[Tick]) -> Option<Side> {
        let positions = Arc::new(positions::DefaultPositionManager::new());
        let portfolio =
            portfolio::DefaultPortfolio::new(positions.clone(), UsdMicros::from_usd(1_000.0).ok()?);
        let policy = policy::Policy {
            mode: Mode::Replay,
            kill_switch_path: std::path::PathBuf::from("kill.flag"),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };

        let candidate_mints = [self.mint];
        let mut prices_usd = HashMap::new();
        let current = history.last()?.price_usd;
        prices_usd.insert(self.mint, current);
        let mut price_history_usd = HashMap::new();
        price_history_usd.insert(
            self.mint,
            history.iter().map(|t| t.price_usd).collect::<Vec<_>>(),
        );

        let curves = HashMap::new();
        let risk_scores = HashMap::new();
        let recent_trades: Vec<ingest::TradeUpdate> = Vec::new();
        let copy_allowlist = Default::default();
        let perp_quotes = Default::default();
        let alpha_scores = Default::default();

        let ctx = strategy::StrategyContext {
            now: history.last()?.observed_at,
            engine_config: &self.engine_config,
            portfolio: &portfolio,
            positions: positions.as_ref(),
            policy: &policy,
            kill_tripped: false,
            candidate_mints: &candidate_mints,
            prices_usd: &prices_usd,
            price_history_usd: &price_history_usd,
            curves: &curves,
            risk_scores: &risk_scores,
            recent_trades: &recent_trades,
            copy_allowlist: &copy_allowlist,
            perp_quotes: &perp_quotes,
            alpha_scores: &alpha_scores,
        };

        let signals = self.strategy.evaluate(&ctx).ok()?;
        signals
            .into_iter()
            .find(|s| s.mint == self.mint && s.confidence >= self.engine_config.min_confidence)
            .map(|s| s.side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use strategy::scalp::{ScalpCandidate, ScalpStrategy};
    use strategy::EngineConfig;
    use types::TokenProgramKind;

    struct AlwaysBuy;
    impl Replay for AlwaysBuy {
        fn decide(&self, _history: &[Tick]) -> Option<Side> {
            Some(Side::Buy)
        }
    }

    #[test]
    fn the_fixture_loads_at_least_two_ticks() {
        let ticks = load_ticks_jsonl(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/testdata/ticks_small.jsonl"
        ))
        .unwrap();
        assert!(ticks.len() >= 2);
    }

    #[test]
    fn a_flat_fixture_with_no_trades_produces_an_empty_report() {
        struct NeverTrade;
        impl Replay for NeverTrade {
            fn decide(&self, _history: &[Tick]) -> Option<Side> {
                None
            }
        }

        let ticks = load_ticks_jsonl(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/testdata/ticks_small.jsonl"
        ))
        .unwrap();
        let backtester = DefaultBacktester;
        let report = backtester
            .run(&ticks, &NeverTrade, &CostModel::zero())
            .unwrap();
        assert_eq!(report.trade_count, 0);
    }

    #[test]
    fn an_always_buy_replay_over_a_rising_fixture_is_net_profitable_with_zero_costs() {
        let ticks = load_ticks_jsonl(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/testdata/ticks_small.jsonl"
        ))
        .unwrap();
        let backtester = DefaultBacktester;
        let report = backtester
            .run(&ticks, &AlwaysBuy, &CostModel::zero())
            .unwrap();
        assert!(report.trade_count > 0);
        assert!(report.total_return > 0.0);
    }

    #[test]
    fn engine_replay_runs_a_real_strategy_through_the_engine() {
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let ticks: Vec<Tick> = load_ticks_jsonl(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/testdata/ticks_small.jsonl"
        ))
        .unwrap()
        .into_iter()
        .map(|t| Tick { mint, ..t })
        .collect();

        let strategy = Arc::new(ScalpStrategy {
            id: types::StrategyId::new(),
            candidates: vec![ScalpCandidate {
                mint,
                estimated_edge_bps: 500,
                side: Side::Buy,
            }],
        });
        let replay = EngineReplay {
            strategy,
            mint,
            engine_config: EngineConfig {
                min_confidence: 0.0,
                fee_bps_round_trip: 100,
                ..EngineConfig::default()
            },
        };

        let backtester = DefaultBacktester;
        let report = backtester.run(&ticks, &replay, &CostModel::zero()).unwrap();

        // A real `strategy::Strategy` wrapped in `EngineReplay`
        // actually decided to trade every bar, through the real
        // engine code path, not a hand-rolled rule.
        assert!(report.trade_count > 0);
    }
}
