//! Adapter that wraps a published `alpha::AlphaCandidate` as a runnable
//! [`Strategy`]. Reads the candidate's current per-mint score out of
//! `ctx.alpha_scores` (already computed upstream by whatever ran the
//! candidate's model this tick) — this adapter never re-scores
//! anything itself, it only turns an already-computed number into a
//! [`StrategySignal`], confidence-scaled by the candidate's own
//! walk-forward IC so a weak candidate can never claim full
//! confidence no matter how extreme its raw score looks.

use types::{Explanation, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct PromotedStrategy {
    pub id: StrategyId,
    pub candidate: alpha::AlphaCandidate,
}

impl Strategy for PromotedStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "promoted"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let Some(scores) = ctx.alpha_scores.get(&self.candidate.id) else {
            return Ok(Vec::new());
        };

        let ic_confidence = self.candidate.ic_report.mean_walk_forward_ic.abs().min(1.0);
        let mut signals = Vec::new();

        for mint in ctx.candidate_mints {
            let Some(score) = scores.get(mint) else {
                continue;
            };
            if *score == 0.0 {
                continue;
            }

            let side = if *score > 0.0 { Side::Buy } else { Side::Sell };
            let confidence = (score.abs().min(1.0)) * ic_confidence;

            let explanation = Explanation::new(format!(
                "promoted: candidate '{}' scored {mint} at {score:.4} (walk-forward IC {:.4})",
                self.candidate.name, self.candidate.ic_report.mean_walk_forward_ic
            ))
            .with_reason(Reason::weighted(
                "alpha_candidate_score",
                format!("{score:.4}"),
                *score,
            ));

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
    use alpha::IcReport;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, TokenProgramKind};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn candidate() -> alpha::AlphaCandidate {
        alpha::AlphaCandidate {
            id: types::AlphaId::new(),
            name: "test_candidate".to_string(),
            feature_set_name: "fs".to_string(),
            ic_report: IcReport {
                ic: 0.3,
                n: 100,
                walk_forward_ics: vec![0.3],
                mean_walk_forward_ic: 0.3,
            },
            published_at: Utc::now(),
        }
    }

    #[test]
    fn a_published_candidate_becomes_a_runnable_strategy() {
        let m = mint();
        let candidate = candidate();
        let strategy = PromotedStrategy {
            id: StrategyId::new(),
            candidate: candidate.clone(),
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        let mut per_mint = std::collections::HashMap::new();
        per_mint.insert(m, 0.9);
        fixture.alpha_scores.insert(candidate.id, per_mint);

        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Buy);
        // Confidence is scaled down by the candidate's own weak IC.
        assert!(signals[0].confidence < 0.9);
    }

    #[test]
    fn no_score_for_this_candidate_emits_nothing() {
        let strategy = PromotedStrategy {
            id: StrategyId::new(),
            candidate: candidate(),
        };
        let config = EngineConfig::default();
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }
}
