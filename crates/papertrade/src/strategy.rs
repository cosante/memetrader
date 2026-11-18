//! Minimal, provisional strategy interface for the paper-trading and
//! evaluation side only. The real `strategy` crate (FP-19, stream C, not
//! yet built as of this writing) will own a policy-and-risk-aware
//! strategy trait with sizing/venue knobs; this one is deliberately
//! narrower — one tick in, one action out, no risk gating — so it never
//! collides with that future crate's name or shape. It exists so paper
//! trading and backtesting have something concrete to rank *today*.
//! `evalkit`'s two baseline strategies implement this trait.

use chrono::{DateTime, Utc};

use types::UsdMicros;

use crate::feed::MarketTick;

/// Read-only view of one paper account's state, handed to a strategy on
/// every tick. Strategies cannot mutate this directly — they return a
/// [`StrategyAction`] and the engine applies the cost model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccountView {
    pub cash_usd_micros: UsdMicros,
    pub position_token_amount: u64,
    pub position_avg_entry_usd: f64,
    pub last_price_usd: f64,
    pub as_of: DateTime<Utc>,
}

/// What a strategy wants to do in response to one tick. Fractions are
/// clamped to `[0.0, 1.0]` by the engine before being applied — a
/// strategy returning `1.5` cannot spend more than it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StrategyAction {
    /// Spend this fraction of current cash on the tick's mint.
    Buy {
        fraction_of_cash: f64,
    },
    /// Sell this fraction of the current open position, if any.
    Sell {
        fraction_of_position: f64,
    },
    Hold,
}

/// A strategy that reacts to one price tick at a time. `on_tick` takes
/// `&mut self` so a strategy may keep rolling state (a moving average, a
/// tick counter) between calls.
pub trait Strategy: Send {
    fn name(&self) -> &str;
    fn on_tick(&mut self, tick: &MarketTick, account: &AccountView) -> StrategyAction;
}

/// Buys a small fixed fraction of cash the first time price rises versus
/// the previous tick (and nothing is held yet), sells the whole position
/// the first time price falls versus the previous tick. Deliberately
/// simple — this exists to exercise the real tick -> strategy -> fill
/// plumbing against a live feed, not as a strategy worth trading real
/// money on. Shared by `papertrade`'s own `live_smoke` example and by
/// `cli`'s `paper --live` subcommand so the two never drift into two
/// slightly different copies of the same logic.
pub struct SimpleLiveMomentum {
    last_price_usd: Option<f64>,
    buy_fraction_of_cash: f64,
}

impl SimpleLiveMomentum {
    pub fn new(buy_fraction_of_cash: f64) -> Self {
        Self {
            last_price_usd: None,
            buy_fraction_of_cash,
        }
    }
}

impl Strategy for SimpleLiveMomentum {
    fn name(&self) -> &str {
        "simple_live_momentum"
    }

    fn on_tick(&mut self, tick: &MarketTick, account: &AccountView) -> StrategyAction {
        let action = match self.last_price_usd {
            Some(prev) if tick.price_usd > prev && account.position_token_amount == 0 => {
                StrategyAction::Buy {
                    fraction_of_cash: self.buy_fraction_of_cash,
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

#[cfg(test)]
mod tests {
    use super::*;

    struct AlwaysHold;
    impl Strategy for AlwaysHold {
        fn name(&self) -> &str {
            "always_hold"
        }
        fn on_tick(&mut self, _tick: &MarketTick, _account: &AccountView) -> StrategyAction {
            StrategyAction::Hold
        }
    }

    #[test]
    fn strategy_trait_is_object_safe_enough_for_a_box() {
        let mut s: Box<dyn Strategy> = Box::new(AlwaysHold);
        let tick = MarketTick {
            mint: "Mint".into(),
            price_usd: 1.0,
            observed_at: Utc::now(),
        };
        let view = AccountView {
            cash_usd_micros: UsdMicros(0),
            position_token_amount: 0,
            position_avg_entry_usd: 0.0,
            last_price_usd: 1.0,
            as_of: Utc::now(),
        };
        assert_eq!(s.on_tick(&tick, &view), StrategyAction::Hold);
        assert_eq!(s.name(), "always_hold");
    }

    fn view_with_position(position_token_amount: u64, last_price_usd: f64) -> AccountView {
        AccountView {
            cash_usd_micros: UsdMicros(0),
            position_token_amount,
            position_avg_entry_usd: 0.0,
            last_price_usd,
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
    fn simple_live_momentum_holds_on_the_first_tick() {
        let mut s = SimpleLiveMomentum::new(0.1);
        let action = s.on_tick(&tick(1.0), &view_with_position(0, 1.0));
        assert_eq!(action, StrategyAction::Hold);
    }

    #[test]
    fn simple_live_momentum_buys_on_a_rise_with_no_position() {
        let mut s = SimpleLiveMomentum::new(0.25);
        let _ = s.on_tick(&tick(1.0), &view_with_position(0, 1.0));
        let action = s.on_tick(&tick(1.1), &view_with_position(0, 1.0));
        assert_eq!(
            action,
            StrategyAction::Buy {
                fraction_of_cash: 0.25
            }
        );
    }

    #[test]
    fn simple_live_momentum_sells_on_a_fall_while_holding() {
        let mut s = SimpleLiveMomentum::new(0.1);
        let _ = s.on_tick(&tick(1.1), &view_with_position(5, 1.1));
        let action = s.on_tick(&tick(1.0), &view_with_position(5, 1.1));
        assert_eq!(
            action,
            StrategyAction::Sell {
                fraction_of_position: 1.0
            }
        );
    }

    #[test]
    fn simple_live_momentum_holds_on_a_rise_while_already_holding() {
        let mut s = SimpleLiveMomentum::new(0.1);
        let _ = s.on_tick(&tick(1.0), &view_with_position(5, 1.0));
        let action = s.on_tick(&tick(1.1), &view_with_position(5, 1.0));
        assert_eq!(action, StrategyAction::Hold);
    }
}
