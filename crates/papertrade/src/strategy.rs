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
}
