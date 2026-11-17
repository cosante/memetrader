//! Two simple baseline strategies to rank on the leaderboard. Neither is
//! meant to be good — they exist so the leaderboard has at least two real
//! entries to compare a future, smarter strategy against, and so "beats
//! the baseline" has a concrete meaning.

use papertrade::{AccountView, MarketTick, Strategy, StrategyAction};

/// Buys once, on the very first tick it sees, spending `fraction_of_cash`
/// of starting cash, then holds forever — never sells, regardless of
/// price. The simplest possible baseline: "did just owning it beat
/// trading it?".
pub struct BuyAndHold {
    fraction_of_cash: f64,
    bought: bool,
}

impl BuyAndHold {
    pub fn new(fraction_of_cash: f64) -> Self {
        Self {
            fraction_of_cash: fraction_of_cash.clamp(0.0, 1.0),
            bought: false,
        }
    }
}

impl Default for BuyAndHold {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl Strategy for BuyAndHold {
    fn name(&self) -> &str {
        "buy_and_hold"
    }

    fn on_tick(&mut self, _tick: &MarketTick, _account: &AccountView) -> StrategyAction {
        if self.bought {
            StrategyAction::Hold
        } else {
            self.bought = true;
            StrategyAction::Buy {
                fraction_of_cash: self.fraction_of_cash,
            }
        }
    }
}

/// Buys when the price rises more than `threshold_pct` above its own
/// trailing simple moving average over `window` ticks, and sells the
/// whole position when it falls more than `threshold_pct` below it.
/// Classic, deliberately simple momentum/breakout baseline — no stop
/// loss, no position sizing beyond `fraction_of_cash`, no multi-asset
/// awareness.
pub struct MomentumThreshold {
    window: usize,
    threshold_pct: f64,
    fraction_of_cash: f64,
    prices: std::collections::VecDeque<f64>,
}

impl MomentumThreshold {
    pub fn new(window: usize, threshold_pct: f64, fraction_of_cash: f64) -> Self {
        Self {
            window: window.max(1),
            threshold_pct: threshold_pct.abs(),
            fraction_of_cash: fraction_of_cash.clamp(0.0, 1.0),
            prices: std::collections::VecDeque::new(),
        }
    }

    fn moving_average(&self) -> Option<f64> {
        if self.prices.is_empty() {
            return None;
        }
        Some(self.prices.iter().sum::<f64>() / self.prices.len() as f64)
    }
}

impl Default for MomentumThreshold {
    fn default() -> Self {
        Self::new(5, 2.0, 0.5)
    }
}

impl Strategy for MomentumThreshold {
    fn name(&self) -> &str {
        "momentum_threshold"
    }

    fn on_tick(&mut self, tick: &MarketTick, account: &AccountView) -> StrategyAction {
        let action = match self.moving_average() {
            Some(avg) if avg > 0.0 => {
                let pct_above = (tick.price_usd - avg) / avg * 100.0;
                if pct_above > self.threshold_pct && account.position_token_amount == 0 {
                    StrategyAction::Buy {
                        fraction_of_cash: self.fraction_of_cash,
                    }
                } else if pct_above < -self.threshold_pct && account.position_token_amount > 0 {
                    StrategyAction::Sell {
                        fraction_of_position: 1.0,
                    }
                } else {
                    StrategyAction::Hold
                }
            }
            _ => StrategyAction::Hold,
        };

        self.prices.push_back(tick.price_usd);
        if self.prices.len() > self.window {
            self.prices.pop_front();
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use types::UsdMicros;

    fn view(cash: f64, position_tokens: u64, last_price: f64) -> AccountView {
        AccountView {
            cash_usd_micros: UsdMicros::from_usd(cash).unwrap(),
            position_token_amount: position_tokens,
            position_avg_entry_usd: 0.0,
            last_price_usd: last_price,
            as_of: Utc::now(),
        }
    }

    fn tick(price: f64) -> MarketTick {
        MarketTick {
            mint: "Mint".into(),
            price_usd: price,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn buy_and_hold_buys_exactly_once() {
        let mut s = BuyAndHold::new(0.5);
        let a = s.on_tick(&tick(1.0), &view(100.0, 0, 1.0));
        assert_eq!(
            a,
            StrategyAction::Buy {
                fraction_of_cash: 0.5
            }
        );
        let b = s.on_tick(&tick(2.0), &view(50.0, 50, 2.0));
        assert_eq!(b, StrategyAction::Hold);
        let c = s.on_tick(&tick(0.1), &view(50.0, 50, 0.1));
        assert_eq!(c, StrategyAction::Hold);
    }

    #[test]
    fn momentum_holds_until_the_window_has_data() {
        let mut s = MomentumThreshold::new(5, 2.0, 1.0);
        // First tick: no moving average yet, must hold.
        assert_eq!(
            s.on_tick(&tick(1.0), &view(100.0, 0, 1.0)),
            StrategyAction::Hold
        );
    }

    #[test]
    fn momentum_buys_on_a_breakout_above_threshold() {
        let mut s = MomentumThreshold::new(3, 2.0, 1.0);
        for p in [1.0, 1.0, 1.0] {
            s.on_tick(&tick(p), &view(100.0, 0, p));
        }
        // Moving average is ~1.0; a jump to 1.10 is +10%, breaching 2%.
        let action = s.on_tick(&tick(1.10), &view(100.0, 0, 1.10));
        assert_eq!(
            action,
            StrategyAction::Buy {
                fraction_of_cash: 1.0
            }
        );
    }

    #[test]
    fn momentum_sells_on_a_breakdown_below_threshold() {
        let mut s = MomentumThreshold::new(3, 2.0, 1.0);
        for p in [1.0, 1.0, 1.0] {
            s.on_tick(&tick(p), &view(0.0, 100, p));
        }
        let action = s.on_tick(&tick(0.90), &view(0.0, 100, 0.90));
        assert_eq!(
            action,
            StrategyAction::Sell {
                fraction_of_position: 1.0
            }
        );
    }

    #[test]
    fn momentum_holds_inside_the_threshold_band() {
        let mut s = MomentumThreshold::new(3, 5.0, 1.0);
        for p in [1.0, 1.0, 1.0] {
            s.on_tick(&tick(p), &view(100.0, 0, p));
        }
        // +1% move is inside a 5% threshold band.
        let action = s.on_tick(&tick(1.01), &view(100.0, 0, 1.01));
        assert_eq!(action, StrategyAction::Hold);
    }
}
