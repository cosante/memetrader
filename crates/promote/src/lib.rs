//! `promote`: auto-promotion of winning alphas and strategies from
//! research into the live registry, with rollback. This is how a
//! candidate that `alpha::publish` already gated, and that
//! `backtest`/paper trading already proved out, becomes the thing
//! `strategy::StrategyRegistry` actually runs for a slot — without a
//! human clicking "deploy" on every single change, while still never
//! letting an agent flip a slot to `types::Mode::Live` without the
//! two-agent agreement `policy::VoteThresholds` calls for.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-21-promote.md` for the full
//! spec this crate implements. Note: that spec names a future `report`
//! crate (FP-37, not yet built as of this crate landing) as a workspace
//! dependency; this crate uses `storage`'s own `reports` table directly
//! instead (see `storage`'s doc comment: "denormalized report rows for
//! `report`/`promote`" — that table was built with exactly this crate in
//! mind), so it never has to block on `report` landing first.
//!
//! This crate never reads or logs a key, never raises a `policy::Caps`
//! cap, never clears the kill switch, and never exports the keystore —
//! it does not even depend on `keystore`/`signer`/`kill`.

#![forbid(unsafe_code)]

pub mod audit;
pub mod champion;
mod error;
pub mod gates;
pub mod live_canary;
pub mod mcp;
pub mod paper_window;
pub mod rollback;

use agents_runtime::Voter;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use champion::{ChampionChallenger, ChampionRecord, Slot};
pub use error::{PromoteError, PromoteResult};
pub use gates::{Gate, GateOutcome, PromotionGate};
pub use live_canary::{CanaryProgress, LiveCanary};
pub use paper_window::PaperWindowRequirement;
pub use rollback::Rollback;

/// Identifies one promotion decision (a `Promoted` or a `Blocked`
/// outcome both get considered, but only a `Promoted` one is persisted
/// with an id — see [`Promotion`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PromotionId(pub Uuid);

impl PromotionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for PromotionId {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything a [`Gate`] needs to judge one promotion candidate, already
/// gathered from `alpha` (walk-forward IC), `backtest`/paper trading
/// (P&L, trade count, drawdown), and tagged with the `strategy` slot it
/// would run under.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateEvidence {
    pub alpha_id: types::AlphaId,
    pub strategy_id: types::StrategyId,
    pub mean_walk_forward_ic: f64,
    pub paper_pnl_usd_micros: types::UsdMicros,
    pub trade_count: u64,
    pub max_drawdown: f64,
}

impl CandidateEvidence {
    /// Builds evidence straight from a published `alpha::AlphaCandidate`
    /// and the `backtest::BacktestReport` that proved it out, so callers
    /// never have to hand-copy `mean_walk_forward_ic`/`trade_count`/
    /// `max_drawdown` out of those two crates themselves.
    pub fn from_alpha_and_backtest(
        candidate: &alpha::AlphaCandidate,
        strategy_id: types::StrategyId,
        paper_pnl_usd_micros: types::UsdMicros,
        backtest_report: &backtest::BacktestReport,
    ) -> Self {
        Self {
            alpha_id: candidate.id,
            strategy_id,
            mean_walk_forward_ic: candidate.ic_report.mean_walk_forward_ic,
            paper_pnl_usd_micros,
            trade_count: backtest_report.trade_count as u64,
            max_drawdown: backtest_report.max_drawdown,
        }
    }
}

/// A real promotion decision: a candidate that cleared its [`Gate`],
/// beat its slot's current champion, and (for a `types::Mode::Live`
/// target) had the required two-agent agreement already recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Promotion {
    pub id: PromotionId,
    pub slot: Slot,
    pub evidence: CandidateEvidence,
    pub target_mode: types::Mode,
    pub decided_at: DateTime<Utc>,
}

/// What [`Promoter::consider`] decided this round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PromotionOutcome {
    Promoted(Promotion),
    /// The gate, or the champion comparison, blocked it — `reasons` is
    /// never empty.
    Blocked {
        slot: Slot,
        reasons: Vec<String>,
    },
    /// Passed the gate and beats the champion, but a `types::Mode::Live`
    /// target still needs more agent approvals than are currently
    /// recorded for the given vote.
    AwaitingTwoAgentApproval {
        slot: Slot,
        votes_cast: usize,
        votes_required: u32,
    },
}

/// The exact content two independent agents must agree on before a slot
/// may go live: which slot, which published alpha, which strategy. Both
/// agents hash the same fields independently (via
/// [`types::hash_intent`] + [`agents_runtime::vote_id_for_intent_hash`])
/// and land on the same `types::VoteId` with no coordination needed —
/// the same trick `agents_runtime` already uses for every other large
/// action.
#[derive(Debug, Clone, Serialize)]
pub struct LivePromotionIntent {
    pub slot: Slot,
    pub alpha_id: types::AlphaId,
    pub strategy_id: types::StrategyId,
}

/// The [`types::IntentHash`] a second agent independently casting a vote
/// for this exact live promotion must also arrive at — see
/// [`LivePromotionIntent`].
pub fn live_promotion_intent_hash(
    slot: Slot,
    alpha_id: types::AlphaId,
    strategy_id: types::StrategyId,
) -> PromoteResult<types::IntentHash> {
    Ok(types::hash_intent(&LivePromotionIntent {
        slot,
        alpha_id,
        strategy_id,
    })?)
}

/// Considers one candidate for one slot, and rolls a slot's champion
/// back on a later gate breach. Implemented by [`DefaultPromoter`].
pub trait Promoter {
    fn consider(
        &mut self,
        slot: Slot,
        evidence: CandidateEvidence,
        target_mode: types::Mode,
    ) -> PromoteResult<PromotionOutcome>;

    fn rollback(&mut self, slot: Slot, reason: &str) -> PromoteResult<Option<Rollback>>;
}

/// The one real [`Promoter`]: a [`PromotionGate`], a
/// [`ChampionChallenger`] table, and a `&dyn storage::Store` for the
/// audit trail and the two-agent vote check (via
/// `agents_runtime::VoteTable`), plus the `policy::VoteThresholds` the
/// owner already set for "how many agents must agree before a live,
/// high-stakes action" — reused here as-is rather than this crate
/// inventing a second threshold the owner would have to keep in sync
/// with the first.
pub struct DefaultPromoter<'a> {
    store: &'a dyn storage::Store,
    gate: PromotionGate,
    champions: ChampionChallenger,
    vote_thresholds: policy::VoteThresholds,
}

impl<'a> DefaultPromoter<'a> {
    pub fn new(
        store: &'a dyn storage::Store,
        gate: PromotionGate,
        vote_thresholds: policy::VoteThresholds,
    ) -> Self {
        Self {
            store,
            gate,
            champions: ChampionChallenger::new(),
            vote_thresholds,
        }
    }

    pub fn champion(&self, slot: Slot) -> Option<&ChampionRecord> {
        self.champions.champion(slot)
    }

    pub fn previous_champion(&self, slot: Slot) -> Option<&ChampionRecord> {
        self.champions.previous_champion(slot)
    }
}

impl<'a> Promoter for DefaultPromoter<'a> {
    fn consider(
        &mut self,
        slot: Slot,
        evidence: CandidateEvidence,
        target_mode: types::Mode,
    ) -> PromoteResult<PromotionOutcome> {
        if let GateOutcome::Blocked(reasons) = self.gate.check(&evidence) {
            return Ok(PromotionOutcome::Blocked { slot, reasons });
        }
        if !self.champions.challenger_wins(slot, &evidence) {
            return Ok(PromotionOutcome::Blocked {
                slot,
                reasons: vec![
                    "challenger does not beat the slot's current champion's walk-forward IC"
                        .to_string(),
                ],
            });
        }

        if target_mode == types::Mode::Live {
            let votes_required = self.vote_thresholds.required_votes_for_live_post;
            let intent_hash =
                live_promotion_intent_hash(slot, evidence.alpha_id, evidence.strategy_id)?;
            let voter = agents_runtime::VoteTable::new(self.store);
            let votes_cast = voter.agreement_count(&intent_hash, Utc::now())?;
            if votes_cast < votes_required {
                return Ok(PromotionOutcome::AwaitingTwoAgentApproval {
                    slot,
                    votes_cast: votes_cast as usize,
                    votes_required,
                });
            }
        }

        let promotion = Promotion {
            id: PromotionId::new(),
            slot,
            evidence: evidence.clone(),
            target_mode,
            decided_at: Utc::now(),
        };
        self.champions.set_champion(
            slot,
            ChampionRecord {
                alpha_id: evidence.alpha_id,
                strategy_id: evidence.strategy_id,
                evidence,
                promoted_at: promotion.decided_at,
            },
        );
        audit::record_promotion(self.store, &promotion)?;
        Ok(PromotionOutcome::Promoted(promotion))
    }

    fn rollback(&mut self, slot: Slot, reason: &str) -> PromoteResult<Option<Rollback>> {
        let Some((demoted, restored)) = self.champions.rollback(slot) else {
            return Ok(None);
        };
        let record = rollback::build(slot, &demoted, restored.as_ref(), reason);
        let final_pnl = strategy::StrategyPnL {
            strategy_id: demoted.strategy_id,
            realized_usd_micros: demoted.evidence.paper_pnl_usd_micros,
            trade_count: demoted.evidence.trade_count,
        };
        audit::record_rollback(self.store, &record, &final_pnl)?;
        Ok(Some(record))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use types::UsdMicros;

    use crate::CandidateEvidence;

    pub fn evidence(ic: f64) -> CandidateEvidence {
        CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: ic,
            paper_pnl_usd_micros: UsdMicros(1_000_000),
            trade_count: 50,
            max_drawdown: 0.05,
        }
    }

    pub fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = storage::open(dir.path().join("promote.redb")).expect("open store");
        (dir, db)
    }
}

#[cfg(test)]
mod tests {
    use agents_runtime::{Vote, VoteTable, Voter};

    use super::*;
    use test_support::{evidence, open_store};

    fn new_promoter(db: &storage::Db) -> DefaultPromoter<'_> {
        DefaultPromoter::new(
            db,
            PromotionGate::default(),
            policy::VoteThresholds::default(),
        )
    }

    /// Casts one approving vote for a live promotion of
    /// `(slot, alpha_id, strategy_id)` from `agent`, the exact way a real
    /// agent would: independently compute the intent hash, never read or
    /// reuse another agent's vote id.
    fn approve_live_promotion(
        db: &storage::Db,
        agent: types::AgentId,
        slot: Slot,
        alpha_id: types::AlphaId,
        strategy_id: types::StrategyId,
    ) {
        let intent_hash = live_promotion_intent_hash(slot, alpha_id, strategy_id).unwrap();
        VoteTable::new(db)
            .cast(&Vote {
                agent,
                approve: true,
                intent_hash,
                reason: "paper track record looks good".to_string(),
                cast_at: Utc::now(),
                expires_at: Utc::now() + chrono::Duration::hours(1),
            })
            .expect("cast vote");
    }

    #[test]
    fn a_strong_candidate_is_promoted_to_paper_with_no_vote_needed() {
        let (_dir, db) = open_store();
        let mut promoter = new_promoter(&db);

        let outcome = promoter
            .consider(Slot::Scalp, evidence(0.3), types::Mode::Paper)
            .expect("consider");
        assert!(matches!(outcome, PromotionOutcome::Promoted(_)));
        assert!(promoter.champion(Slot::Scalp).is_some());
    }

    #[test]
    fn a_weak_candidate_is_blocked_by_the_gate() {
        let (_dir, db) = open_store();
        let mut promoter = new_promoter(&db);

        let mut weak = evidence(0.3);
        weak.mean_walk_forward_ic = 0.0;
        let outcome = promoter
            .consider(Slot::Scalp, weak, types::Mode::Paper)
            .expect("consider");
        match outcome {
            PromotionOutcome::Blocked { reasons, .. } => assert!(!reasons.is_empty()),
            other => panic!("expected Blocked, got {other:?}"),
        }
        assert!(promoter.champion(Slot::Scalp).is_none());
    }

    #[test]
    fn live_promotion_awaits_two_agent_approval_with_only_one_vote() {
        let (_dir, db) = open_store();
        let candidate = evidence(0.3);
        approve_live_promotion(
            &db,
            types::AgentId::ClaudeCode,
            Slot::Scalp,
            candidate.alpha_id,
            candidate.strategy_id,
        );

        let mut promoter = new_promoter(&db);
        let outcome = promoter
            .consider(Slot::Scalp, candidate, types::Mode::Live)
            .expect("consider");
        match outcome {
            PromotionOutcome::AwaitingTwoAgentApproval {
                votes_cast,
                votes_required,
                ..
            } => {
                assert_eq!(votes_cast, 1);
                assert_eq!(votes_required, 2);
            }
            other => panic!("expected AwaitingTwoAgentApproval, got {other:?}"),
        }
    }

    #[test]
    fn live_promotion_proceeds_once_two_distinct_agents_approve() {
        let (_dir, db) = open_store();
        let candidate = evidence(0.3);
        for agent in [types::AgentId::ClaudeCode, types::AgentId::GrokBot] {
            approve_live_promotion(
                &db,
                agent,
                Slot::Scalp,
                candidate.alpha_id,
                candidate.strategy_id,
            );
        }

        let mut promoter = new_promoter(&db);
        let outcome = promoter
            .consider(Slot::Scalp, candidate, types::Mode::Live)
            .expect("consider");
        match outcome {
            PromotionOutcome::Promoted(promotion) => {
                assert_eq!(promotion.target_mode, types::Mode::Live);
            }
            other => panic!("expected Promoted, got {other:?}"),
        }
    }

    #[test]
    fn a_vote_for_a_different_strategy_id_does_not_count() {
        let (_dir, db) = open_store();
        let candidate = evidence(0.3);
        // Approves a live promotion for an unrelated strategy id — must
        // not be mistaken for approval of `candidate`.
        approve_live_promotion(
            &db,
            types::AgentId::ClaudeCode,
            Slot::Scalp,
            types::AlphaId::new(),
            types::StrategyId::new(),
        );

        let mut promoter = new_promoter(&db);
        let outcome = promoter
            .consider(Slot::Scalp, candidate, types::Mode::Live)
            .expect("consider");
        match outcome {
            PromotionOutcome::AwaitingTwoAgentApproval { votes_cast, .. } => {
                assert_eq!(votes_cast, 0);
            }
            other => panic!("expected AwaitingTwoAgentApproval, got {other:?}"),
        }
    }

    #[test]
    fn rollback_demotes_the_current_champion_and_restores_the_previous_one() {
        let (_dir, db) = open_store();
        let mut promoter = new_promoter(&db);

        promoter
            .consider(Slot::Scalp, evidence(0.2), types::Mode::Paper)
            .expect("first promotion");
        promoter
            .consider(Slot::Scalp, evidence(0.4), types::Mode::Paper)
            .expect("second, stronger promotion");
        assert_eq!(
            promoter
                .champion(Slot::Scalp)
                .unwrap()
                .evidence
                .mean_walk_forward_ic,
            0.4
        );

        let rollback = promoter
            .rollback(Slot::Scalp, "max drawdown breached")
            .expect("rollback")
            .expect("a champion existed to roll back");
        assert_eq!(rollback.slot, Slot::Scalp);
        assert!(rollback.rolled_back_to.is_some());
        assert_eq!(
            promoter
                .champion(Slot::Scalp)
                .unwrap()
                .evidence
                .mean_walk_forward_ic,
            0.2
        );
    }

    #[test]
    fn rolling_back_an_empty_slot_returns_none() {
        let (_dir, db) = open_store();
        let mut promoter = new_promoter(&db);
        assert!(promoter
            .rollback(Slot::Scalp, "nothing to roll back")
            .unwrap()
            .is_none());
    }
}
