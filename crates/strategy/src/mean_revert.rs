//! Mean-reversion on a defined window: buys a mint trading well below
//! its own recent mean (z-score below `-z_threshold`), sells one well
//! above it.

use types::{Explanation, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct MeanRevertStrategy {
    pub id: StrategyId,
    pub window: usize,
    pub z_threshold: f64,
}

impl Strategy for MeanRevertStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "mean_revert"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let mut signals = Vec::new();

        for mint in ctx.candidate_mints {
            let Some(history) = ctx.price_history_usd.get(mint) else {
                continue;
            };
            if history.len() < self.window {
                continue;
            }

            let window = &history[history.len() - self.window..];
            let mean = window.iter().sum::<f64>() / window.len() as f64;
            let variance =
                window.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / window.len().max(2) as f64;
            let stddev = variance.sqrt();
            if stddev <= 0.0 {
                continue;
            }

            let last = *window.last().expect("window is non-empty");
            let z = (last - mean) / stddev;

            if z.abs() < self.z_threshold {
                continue;
            }

            // Far below the mean -> expect reversion up -> buy.
            // Far above the mean -> expect reversion down -> sell.
            let side = if z < 0.0 { Side::Buy } else { Side::Sell };
            let confidence = (z.abs() / (self.z_threshold * 3.0)).clamp(0.0, 1.0);

            let explanation = Explanation::new(format!(
                "mean_revert: {mint} is {z:.2} std devs from its {}-point mean",
                self.window
            ))
            .with_reason(Reason::weighted("z_score", format!("{z:.4}"), z));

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
    use types::{Mint, TokenProgramKind};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn a_sharp_dip_below_the_mean_emits_a_buy() {
        let m = mint();
        let strategy = MeanRevertStrategy {
            id: StrategyId::new(),
            window: 5,
            z_threshold: 1.0,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture
            .price_history_usd
            .insert(m, vec![1.0, 1.0, 1.0, 1.0, 0.5]);
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Buy);
    }

    #[test]
    fn a_flat_series_has_zero_stddev_and_emits_nothing() {
        let m = mint();
        let strategy = MeanRevertStrategy {
            id: StrategyId::new(),
            window: 5,
            z_threshold: 1.0,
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
