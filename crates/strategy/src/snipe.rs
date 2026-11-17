//! New-pool snipe that still requires sim + risk scores. **Never emits
//! a signal for a mint with no risk score at all, or with a
//! [`risk::RiskBand::Dangerous`] score** — a snipe is the highest-risk
//! strategy in this crate, so it is the one most strictly gated on
//! real risk data actually being present.

use types::{Explanation, Mint, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct SnipeStrategy {
    pub id: StrategyId,
    /// Freshly-created mints this strategy is considering sniping.
    pub new_mints: Vec<Mint>,
}

impl Strategy for SnipeStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "snipe"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        use risk::RiskBand;

        let mut signals = Vec::new();
        for mint in &self.new_mints {
            let Some(score) = ctx.risk_scores.get(mint) else {
                // No risk check has run yet for this mint: a snipe
                // strategy never guesses here, it waits for the next
                // tick once `risk` has actually reported.
                continue;
            };
            if score.band() == RiskBand::Dangerous {
                continue;
            }

            let confidence = match score.band() {
                RiskBand::Safe => 0.8,
                RiskBand::Caution => 0.4,
                RiskBand::Dangerous => unreachable!("filtered above"),
            };

            let explanation = Explanation::new(format!(
                "snipe: new pool for {mint}, risk score {} ({:?})",
                score.0,
                score.band()
            ))
            .with_reason(Reason::new("new_pool", "freshly created mint"));

            signals.push(StrategySignal::new(
                self.id,
                *mint,
                Side::Buy,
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
    use risk::RiskScore;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn a_mint_with_no_risk_score_is_skipped() {
        let strategy = SnipeStrategy {
            id: StrategyId::new(),
            new_mints: vec![mint()],
        };
        let config = EngineConfig::default();
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }

    #[test]
    fn a_dangerous_mint_never_emits_a_signal() {
        let m = mint();
        let strategy = SnipeStrategy {
            id: StrategyId::new(),
            new_mints: vec![m],
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.risk_scores.insert(m, RiskScore(90));
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }

    #[test]
    fn a_safe_mint_emits_a_signal() {
        let m = mint();
        let strategy = SnipeStrategy {
            id: StrategyId::new(),
            new_mints: vec![m],
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.risk_scores.insert(m, RiskScore(5));
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
    }
}
