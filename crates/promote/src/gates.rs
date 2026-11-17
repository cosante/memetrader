//! Owner-configurable promotion gates: minimum walk-forward IC, minimum
//! paper P&L, minimum trade count, maximum drawdown. Every field has a
//! safe, conservative default — the owner tightens or loosens them by
//! constructing a [`PromotionGate`] from a config the owner edits (this
//! crate loads nothing from disk itself; wiring a real config file is a
//! future `ops`/`cli` concern, same "load-only, agent cannot write it"
//! convention as `policy`).

use serde::{Deserialize, Serialize};

use crate::CandidateEvidence;

/// A weak candidate must never be promoted. Every threshold below is a
/// *minimum bar to clear*, not a target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PromotionGate {
    /// The published candidate's walk-forward IC must be at least this
    /// high, in absolute value is NOT taken — a negative IC never passes,
    /// since a strategy that is confidently wrong is not promotable
    /// without first flipping its sign upstream in `alpha`.
    pub min_mean_walk_forward_ic: f64,
    /// Realized paper P&L so far must be at or above this (can be
    /// negative, e.g. `-$5` to tolerate noise on a small sample).
    pub min_paper_pnl_usd_micros: types::UsdMicros,
    /// Below this many recorded trades, the sample is too small to
    /// trust regardless of how good the other numbers look.
    pub min_trades: u64,
    /// A max drawdown (0.0-1.0 fraction) at or above this blocks
    /// promotion outright.
    pub max_drawdown: f64,
}

impl Default for PromotionGate {
    /// Conservative defaults: a small positive edge, break-even-or-better
    /// paper P&L, a real sample size, and a drawdown ceiling tight enough
    /// that nothing with a rough paper track record slips through.
    fn default() -> Self {
        Self {
            min_mean_walk_forward_ic: 0.05,
            min_paper_pnl_usd_micros: types::UsdMicros::ZERO,
            min_trades: 30,
            max_drawdown: 0.25,
        }
    }
}

/// Result of checking one [`CandidateEvidence`] against a [`Gate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GateOutcome {
    Pass,
    /// Never empty when returned — always names at least one failed
    /// threshold, so a blocked candidate's `mcp::CandidateView` can show
    /// exactly why.
    Blocked(Vec<String>),
}

impl GateOutcome {
    pub fn is_pass(&self) -> bool {
        matches!(self, GateOutcome::Pass)
    }
}

/// Anything that can gate a promotion candidate. Implemented by
/// [`PromotionGate`]; kept as its own trait (per FP-21's "Key traits:
/// `Promoter`, `Gate`") so a future composite gate (e.g. "any of these
/// N sub-gates") can be added without touching [`crate::DefaultPromoter`].
pub trait Gate: Send + Sync {
    fn check(&self, evidence: &CandidateEvidence) -> GateOutcome;
}

impl PromotionGate {
    pub fn evaluate(&self, evidence: &CandidateEvidence) -> GateOutcome {
        let mut reasons = Vec::new();

        if evidence.mean_walk_forward_ic < self.min_mean_walk_forward_ic {
            reasons.push(format!(
                "mean walk-forward IC {:.4} is below the minimum {:.4}",
                evidence.mean_walk_forward_ic, self.min_mean_walk_forward_ic
            ));
        }
        if evidence.paper_pnl_usd_micros.0 < self.min_paper_pnl_usd_micros.0 {
            reasons.push(format!(
                "paper P&L {} is below the minimum {}",
                evidence.paper_pnl_usd_micros, self.min_paper_pnl_usd_micros
            ));
        }
        if evidence.trade_count < self.min_trades {
            reasons.push(format!(
                "trade count {} is below the minimum {}",
                evidence.trade_count, self.min_trades
            ));
        }
        if evidence.max_drawdown >= self.max_drawdown {
            reasons.push(format!(
                "max drawdown {:.4} is at or above the ceiling {:.4}",
                evidence.max_drawdown, self.max_drawdown
            ));
        }

        if reasons.is_empty() {
            GateOutcome::Pass
        } else {
            GateOutcome::Blocked(reasons)
        }
    }
}

impl Gate for PromotionGate {
    fn check(&self, evidence: &CandidateEvidence) -> GateOutcome {
        self.evaluate(evidence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::UsdMicros;

    fn strong_evidence() -> CandidateEvidence {
        CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: 0.2,
            paper_pnl_usd_micros: UsdMicros(5_000_000),
            trade_count: 100,
            max_drawdown: 0.05,
        }
    }

    #[test]
    fn strong_evidence_passes_the_default_gate() {
        let gate = PromotionGate::default();
        assert_eq!(gate.check(&strong_evidence()), GateOutcome::Pass);
    }

    #[test]
    fn a_weak_ic_is_blocked_with_a_named_reason() {
        let gate = PromotionGate::default();
        let mut evidence = strong_evidence();
        evidence.mean_walk_forward_ic = 0.01;
        match gate.check(&evidence) {
            GateOutcome::Blocked(reasons) => {
                assert_eq!(reasons.len(), 1);
                assert!(reasons[0].contains("walk-forward IC"));
            }
            GateOutcome::Pass => panic!("a weak IC must never pass"),
        }
    }

    #[test]
    fn a_negative_ic_is_blocked_not_rescued_by_absolute_value() {
        let gate = PromotionGate::default();
        let mut evidence = strong_evidence();
        evidence.mean_walk_forward_ic = -0.4;
        assert!(!gate.check(&evidence).is_pass());
    }

    #[test]
    fn multiple_failures_are_all_named() {
        let gate = PromotionGate::default();
        let evidence = CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: 0.0,
            paper_pnl_usd_micros: UsdMicros(-1),
            trade_count: 1,
            max_drawdown: 0.9,
        };
        match gate.check(&evidence) {
            GateOutcome::Blocked(reasons) => assert_eq!(reasons.len(), 4),
            GateOutcome::Pass => panic!("four-way-failing evidence must never pass"),
        }
    }

    #[test]
    fn a_drawdown_at_exactly_the_ceiling_blocks() {
        let gate = PromotionGate::default();
        let mut evidence = strong_evidence();
        evidence.max_drawdown = gate.max_drawdown;
        assert!(!gate.check(&evidence).is_pass());
    }
}
