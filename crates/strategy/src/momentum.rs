//! Short-horizon momentum: buys a mint whose recent price history is
//! trending up over the configured lookback, sells one trending down.

use types::{Explanation, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct MomentumStrategy {
    pub id: StrategyId,
    pub lookback: usize,
    /// Minimum absolute return over `lookback` points before this
    /// strategy considers it a real move rather than noise.
    pub min_abs_return: f64,
}

impl Strategy for MomentumStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "momentum"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let mut signals = Vec::new();

        for mint in ctx.candidate_mints {
            let Some(history) = ctx.price_history_usd.get(mint) else {
                continue;
            };
            if history.len() < self.lookback + 1 {
                continue;
            }

            let window = &history[history.len() - self.lookback - 1..];
            let first = window[0];
            let last = window[window.len() - 1];
            if first <= 0.0 {
                continue;
            }
            let ret = (last - first) / first;

            if ret.abs() < self.min_abs_return {
                continue;
            }

            let side = if ret > 0.0 { Side::Buy } else { Side::Sell };
            let confidence = (ret.abs() / (self.min_abs_return * 4.0)).clamp(0.0, 1.0);

            let explanation = Explanation::new(format!(
                "momentum: {mint} moved {:.2}% over the last {} points",
                ret * 100.0,
                self.lookback
            ))
            .with_reason(Reason::weighted("return", format!("{ret:.4}"), ret));

            signals.push(StrategySignal::new(
                self.id,
                *mint,
                side,
                confidence,
                0,
                ctx.now,
                explanation,
            ));
        }

        Ok(signals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EngineConfig;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    use types::Mint;

    #[test]
    fn a_strong_uptrend_emits_a_buy() {
        let m = mint();
        let strategy = MomentumStrategy {
            id: StrategyId::new(),
            lookback: 4,
            min_abs_return: 0.05,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture
            .price_history_usd
            .insert(m, vec![1.0, 1.05, 1.1, 1.2, 1.3]);
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Buy);
    }

    #[test]
    fn a_flat_series_emits_nothing() {
        let m = mint();
        let strategy = MomentumStrategy {
            id: StrategyId::new(),
            lookback: 4,
            min_abs_return: 0.05,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture
            .price_history_usd
            .insert(m, vec![1.0, 1.0, 1.0, 1.0, 1.0]);
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }
}
