//! Read-only MCP surface for agents: list promotion candidates and shape
//! a *proposal* to promote one. Nothing in this module ever moves a slot
//! to `types::Mode::Live`, raises a `policy::Caps` cap, clears the kill
//! switch, or exports the keystore — there is no such function here, by
//! construction, not by a runtime check. Actually deciding a promotion
//! is [`crate::DefaultPromoter::consider`]'s job, called from outside
//! this module once an owner-run agent loop has a real
//! [`crate::CandidateEvidence`] in hand.

use serde::Serialize;

use crate::champion::{ChampionChallenger, Slot};
use crate::gates::{Gate, GateOutcome};
use crate::CandidateEvidence;

/// One row an MCP `list_candidates` tool can show an agent: the raw
/// evidence plus whether it currently clears the gate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CandidateView {
    pub slot: Slot,
    pub evidence: CandidateEvidence,
    pub gate_pass: bool,
    pub beats_current_champion: bool,
}

pub fn list_candidates(
    gate: &dyn Gate,
    champions: &ChampionChallenger,
    candidates: &[(Slot, CandidateEvidence)],
) -> Vec<CandidateView> {
    candidates
        .iter()
        .map(|(slot, evidence)| CandidateView {
            slot: *slot,
            evidence: evidence.clone(),
            gate_pass: matches!(gate.check(evidence), GateOutcome::Pass),
            beats_current_champion: champions.challenger_wins(*slot, evidence),
        })
        .collect()
}

/// A structured proposal an agent hands to the owner (or to
/// `DefaultPromoter::consider`, which independently re-checks the gate
/// and, for a live target, the two-agent vote — this struct carries no
/// authority of its own).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposePromote {
    pub slot: Slot,
    pub alpha_id: types::AlphaId,
    pub strategy_id: types::StrategyId,
    pub target_mode: types::Mode,
}

pub fn propose(
    slot: Slot,
    alpha_id: types::AlphaId,
    strategy_id: types::StrategyId,
    target_mode: types::Mode,
) -> ProposePromote {
    ProposePromote {
        slot,
        alpha_id,
        strategy_id,
        target_mode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::PromotionGate;
    use types::UsdMicros;

    fn evidence(ic: f64) -> CandidateEvidence {
        CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: ic,
            paper_pnl_usd_micros: UsdMicros(1_000_000),
            trade_count: 50,
            max_drawdown: 0.05,
        }
    }

    #[test]
    fn list_candidates_flags_gate_pass_and_champion_beat_independently() {
        let gate = PromotionGate::default();
        let mut champions = ChampionChallenger::new();
        let strong = evidence(0.5);
        champions.set_champion(
            Slot::Scalp,
            crate::champion::ChampionRecord {
                alpha_id: strong.alpha_id,
                strategy_id: strong.strategy_id,
                evidence: strong.clone(),
                promoted_at: chrono::Utc::now(),
            },
        );

        let weak_but_gate_passing = evidence(0.1);
        let views = list_candidates(
            &gate,
            &champions,
            &[(Slot::Scalp, weak_but_gate_passing.clone())],
        );

        assert_eq!(views.len(), 1);
        assert!(views[0].gate_pass, "0.1 IC clears the default 0.05 gate");
        assert!(
            !views[0].beats_current_champion,
            "0.1 IC does not beat the existing 0.5 IC champion"
        );
    }

    #[test]
    fn propose_carries_no_authority_it_is_a_plain_struct() {
        let proposal = propose(
            Slot::Snipe,
            types::AlphaId::new(),
            types::StrategyId::new(),
            types::Mode::Live,
        );
        assert_eq!(proposal.slot, Slot::Snipe);
        assert_eq!(proposal.target_mode, types::Mode::Live);
    }
}
