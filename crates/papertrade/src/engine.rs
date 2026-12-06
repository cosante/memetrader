//! Ties a [`Strategy`], a [`PriceFeed`], and a [`CostModel`] together into
//! one paper run. Read-only end to end: the engine never holds a signer, a
//! keystore handle, or an RPC send path — it can only observe ticks and
//! mutate its own in-memory [`PaperAccount`].

use chrono::Utc;
use rand::rngs::StdRng;
use rand::SeedableRng;

use types::{PnlSnapshot, StrategyId, UsdMicros, Venue};

use crate::account::PaperAccount;
use crate::costs::CostModel;
use crate::error::PaperResult;
use crate::feed::{MarketTick, PriceFeed};
use crate::strategy::Strategy;
use crate::strategy::StrategyAction;

/// Runs one strategy against one feed, tick by tick, applying the cost
/// model on every buy/sell the strategy requests.
pub struct PaperEngine<S: Strategy> {
    account: PaperAccount,
    strategy: S,
    cost_model: CostModel,
    rng: StdRng,
    ticks_processed: u64,
}

impl<S: Strategy> PaperEngine<S> {
    pub fn new(strategy: S, venue: Venue, starting_cash: UsdMicros, cost_model: CostModel) -> Self {
        Self::with_rng(
            strategy,
            venue,
            starting_cash,
            cost_model,
            StdRng::from_entropy(),
        )
    }

    /// Deterministic constructor for tests/backtests that need
    /// reproducible fill outcomes.
    pub fn with_rng(
        strategy: S,
        venue: Venue,
        starting_cash: UsdMicros,
        cost_model: CostModel,
        rng: StdRng,
    ) -> Self {
        Self {
            account: PaperAccount::new(StrategyId::new(), venue, starting_cash),
            strategy,
            cost_model,
            rng,
            ticks_processed: 0,
        }
    }

    pub fn account(&self) -> &PaperAccount {
        &self.account
    }

    /// Read-only access to the strategy this engine was built with —
    /// added for callers (e.g. `shadow`'s `ShadowEngine`) whose
    /// `Strategy` implementation carries its own extra state (why it
    /// last exited, not just the fill history `account()` already
    /// exposes) that this engine itself has no reason to know about.
    pub fn strategy(&self) -> &S {
        &self.strategy
    }

    pub fn strategy_name(&self) -> &str {
        self.strategy.name()
    }

    pub fn ticks_processed(&self) -> u64 {
        self.ticks_processed
    }

    /// Feeds one tick to the strategy and applies whatever action it
    /// returns, then records the post-tick equity point.
    pub fn process_tick(&mut self, tick: &MarketTick) -> PaperResult<()> {
        let view = self.account.view(tick);
        let action = self.strategy.on_tick(tick, &view);
        match action {
            StrategyAction::Buy { fraction_of_cash } => {
                self.account
                    .buy(tick, fraction_of_cash, &self.cost_model, &mut self.rng)?;
            }
            StrategyAction::Sell {
                fraction_of_position,
            } => {
                if self.account.open_position_token_amount() > 0 {
                    self.account.sell(
                        tick,
                        fraction_of_position,
                        &self.cost_model,
                        &mut self.rng,
                    )?;
                }
            }
            StrategyAction::Hold => {}
        }
        self.account.record_equity(tick.observed_at, tick.price_usd);
        self.ticks_processed += 1;
        Ok(())
    }

    /// Drains every tick from `feed` through [`Self::process_tick`].
    pub fn run(&mut self, feed: &mut dyn PriceFeed) -> PaperResult<()> {
        while let Some(tick) = feed.next_tick()? {
            self.process_tick(&tick)?;
        }
        Ok(())
    }

    /// Current P&L snapshot, marking any open position at `last_price_usd`.
    pub fn pnl_snapshot(&self, last_price_usd: f64) -> PaperResult<PnlSnapshot> {
        self.account.pnl_snapshot(Utc::now(), last_price_usd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategy::AccountView;

    struct BuyOnceThenHold {
        bought: bool,
    }

    impl Strategy for BuyOnceThenHold {
        fn name(&self) -> &str {
            "buy_once_then_hold"
        }
        fn on_tick(&mut self, _tick: &MarketTick, _account: &AccountView) -> StrategyAction {
            if self.bought {
                StrategyAction::Hold
            } else {
                self.bought = true;
                StrategyAction::Buy {
                    fraction_of_cash: 1.0,
                }
            }
        }
    }

    #[test]
    fn engine_runs_a_fixture_feed_and_opens_a_position() {
        let mint = solana_pubkey::Pubkey::new_unique().to_string();
        let mut feed = crate::feed::FixtureFeed::new(vec![
            MarketTick {
                mint: mint.clone(),
                price_usd: 1.0,
                observed_at: Utc::now(),
            },
            MarketTick {
                mint: mint.clone(),
                price_usd: 1.2,
                observed_at: Utc::now(),
            },
            MarketTick {
                mint,
                price_usd: 1.1,
                observed_at: Utc::now(),
            },
        ]);
        let mut engine = PaperEngine::with_rng(
            BuyOnceThenHold { bought: false },
            Venue::Jupiter,
            UsdMicros::from_usd(100.0).unwrap(),
            CostModel {
                failed_tx_rate: 0.0,
                ..CostModel::conservative_default()
            },
            StdRng::seed_from_u64(42),
        );
        engine.run(&mut feed).unwrap();

        assert_eq!(engine.ticks_processed(), 3);
        assert!(engine.account().open_position_token_amount() > 0);
        assert_eq!(engine.account().equity_curve.len(), 3);
    }
}
