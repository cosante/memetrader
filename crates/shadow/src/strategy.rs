//! Bridges [`crate::exit_policy::ExitPolicy`] into `papertrade`'s
//! `Strategy` trait, so every open shadow position still runs through
//! the exact same `papertrade::PaperEngine` fill-simulation code every
//! other paper run in this workspace shares (`paper --live`, `evalkit`,
//! `telebot`) — never a second, hand-rolled fill path.
//!
//! **This is the only place a shadow position ever decides to trade.**
//! It can only ever return [`papertrade::StrategyAction::Buy`] exactly
//! once (on the first tick after the safety gates already passed —
//! [`crate::engine`] only constructs a `PaperEngine` with this strategy
//! after a candidate has cleared every gate) and
//! [`papertrade::StrategyAction::Sell`] when `policy` says to exit.
//! Both actions are applied by `PaperEngine::process_tick` purely
//! in-memory against `papertrade::PaperAccount` — there is no code path
//! from here to a real swap.

use chrono::{DateTime, Utc};
use papertrade::{AccountView, MarketTick, Strategy, StrategyAction};

use crate::exit_policy::{ExitContext, ExitPolicy, ExitReason};

/// One shadow position's strategy: buy on the very first tick it ever
/// sees, then hold until `policy` reports an exit.
pub struct PaperExitStrategy<P: ExitPolicy> {
    policy: P,
    bought: bool,
    entry_price_usd: Option<f64>,
    opened_at: Option<DateTime<Utc>>,
    last_exit_reason: Option<ExitReason>,
}

impl<P: ExitPolicy> PaperExitStrategy<P> {
    pub fn new(policy: P) -> Self {
        Self {
            policy,
            bought: false,
            entry_price_usd: None,
            opened_at: None,
            last_exit_reason: None,
        }
    }

    pub fn entry_price_usd(&self) -> Option<f64> {
        self.entry_price_usd
    }

    pub fn opened_at(&self) -> Option<DateTime<Utc>> {
        self.opened_at
    }

    /// The reason the most recent `Sell` action was returned, if any —
    /// read by [`crate::engine`] right after a tick that closed the
    /// position, so the journal can record *why* without re-deriving
    /// it from price history.
    pub fn last_exit_reason(&self) -> Option<ExitReason> {
        self.last_exit_reason
    }
}

impl<P: ExitPolicy> Strategy for PaperExitStrategy<P> {
    fn name(&self) -> &str {
        self.policy.name()
    }

    fn on_tick(&mut self, tick: &MarketTick, account: &AccountView) -> StrategyAction {
        if !self.bought {
            self.bought = true;
            self.entry_price_usd = Some(tick.price_usd);
            self.opened_at = Some(tick.observed_at);
            return StrategyAction::Buy {
                fraction_of_cash: 1.0,
            };
        }
        if account.position_token_amount == 0 {
            // Already closed (either by a prior tick's Sell, or this
            // engine was never actually filled) — nothing left to do.
            return StrategyAction::Hold;
        }
        let ctx = ExitContext {
            entry_price_usd: self.entry_price_usd.unwrap_or(tick.price_usd),
            last_price_usd: tick.price_usd,
            opened_at: self.opened_at.unwrap_or(tick.observed_at),
            now: tick.observed_at,
        };
        match self.policy.evaluate(&ctx) {
            Some(reason) => {
                self.last_exit_reason = Some(reason);
                StrategyAction::Sell {
                    fraction_of_position: 1.0,
                }
            }
            None => StrategyAction::Hold,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exit_policy::FlatTpStopPolicy;
    use types::UsdMicros;

    fn view(position_token_amount: u64) -> AccountView {
        AccountView {
            cash_usd_micros: UsdMicros::ZERO,
            position_token_amount,
            position_avg_entry_usd: 0.0,
            last_price_usd: 1.0,
            as_of: Utc::now(),
        }
    }

    fn tick(price_usd: f64) -> MarketTick {
        MarketTick {
            mint: "Mint".into(),
            price_usd,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn buys_exactly_once_on_the_first_tick_regardless_of_price() {
        let mut s = PaperExitStrategy::new(FlatTpStopPolicy::default());
        assert_eq!(
            s.on_tick(&tick(1.0), &view(0)),
            StrategyAction::Buy {
                fraction_of_cash: 1.0
            }
        );
        // Second tick, even with a position already open: never buys
        // again.
        assert_eq!(s.on_tick(&tick(1.1), &view(1_000)), StrategyAction::Hold);
    }

    #[test]
    fn sells_the_whole_position_once_the_exit_policy_fires() {
        let mut s = PaperExitStrategy::new(FlatTpStopPolicy::default());
        let _ = s.on_tick(&tick(1.0), &view(0));
        let action = s.on_tick(&tick(1.20), &view(1_000));
        assert_eq!(
            action,
            StrategyAction::Sell {
                fraction_of_position: 1.0
            }
        );
        assert_eq!(s.last_exit_reason(), Some(ExitReason::TakeProfit));
    }

    #[test]
    fn holds_once_the_account_shows_the_position_already_closed() {
        let mut s = PaperExitStrategy::new(FlatTpStopPolicy::default());
        let _ = s.on_tick(&tick(1.0), &view(0));
        assert_eq!(s.on_tick(&tick(5.0), &view(0)), StrategyAction::Hold);
    }
}
