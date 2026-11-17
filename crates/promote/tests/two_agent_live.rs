//! FP-21 acceptance: live promotion needs two-agent agreement when the
//! threshold says so — one approving agent is not enough, two distinct
//! ones are.

use agents_runtime::{Vote, VoteTable, Voter};
use chrono::{Duration, Utc};
use promote::{
    live_promotion_intent_hash, DefaultPromoter, Promoter, PromotionGate, PromotionOutcome, Slot,
};
use types::{AgentId, AlphaId, Mode, StrategyId, UsdMicros};

fn open_store() -> (tempfile::TempDir, storage::Db) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = storage::open(dir.path().join("two_agent_live.redb")).expect("open store");
    (dir, db)
}

fn candidate() -> promote::CandidateEvidence {
    promote::CandidateEvidence {
        alpha_id: AlphaId::new(),
        strategy_id: StrategyId::new(),
        mean_walk_forward_ic: 0.3,
        paper_pnl_usd_micros: UsdMicros(2_000_000),
        trade_count: 100,
        max_drawdown: 0.02,
    }
}

fn approve(db: &storage::Db, agent: AgentId, slot: Slot, candidate: &promote::CandidateEvidence) {
    let intent_hash = live_promotion_intent_hash(slot, candidate.alpha_id, candidate.strategy_id)
        .expect("hash the live promotion intent");
    VoteTable::new(db)
        .cast(&Vote {
            agent,
            approve: true,
            intent_hash,
            reason: "paper track record looks good".to_string(),
            cast_at: Utc::now(),
            expires_at: Utc::now() + Duration::hours(1),
        })
        .expect("cast vote");
}

#[test]
fn one_agent_is_not_enough_for_a_live_promotion() {
    let (_dir, db) = open_store();
    let candidate = candidate();
    approve(&db, AgentId::ClaudeCode, Slot::Scalp, &candidate);

    let mut promoter = DefaultPromoter::new(
        &db,
        PromotionGate::default(),
        policy::VoteThresholds::default(),
    );
    let outcome = promoter
        .consider(Slot::Scalp, candidate, Mode::Live)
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
        other => panic!("one agent must not be enough for a live promotion, got {other:?}"),
    }
    assert!(promoter.champion(Slot::Scalp).is_none());
}

#[test]
fn two_distinct_agents_let_the_live_promotion_through() {
    let (_dir, db) = open_store();
    let candidate = candidate();
    approve(&db, AgentId::ClaudeCode, Slot::Scalp, &candidate);
    approve(&db, AgentId::GrokBot, Slot::Scalp, &candidate);

    let mut promoter = DefaultPromoter::new(
        &db,
        PromotionGate::default(),
        policy::VoteThresholds::default(),
    );
    let outcome = promoter
        .consider(Slot::Scalp, candidate, Mode::Live)
        .expect("consider");

    match outcome {
        PromotionOutcome::Promoted(promotion) => {
            assert_eq!(promotion.target_mode, Mode::Live);
        }
        other => {
            panic!("two distinct agreeing agents must let the promotion through, got {other:?}")
        }
    }
}

#[test]
fn the_same_agent_voting_twice_still_only_counts_once() {
    let (_dir, db) = open_store();
    let candidate = candidate();
    approve(&db, AgentId::ClaudeCode, Slot::Scalp, &candidate);
    approve(&db, AgentId::ClaudeCode, Slot::Scalp, &candidate);

    let mut promoter = DefaultPromoter::new(
        &db,
        PromotionGate::default(),
        policy::VoteThresholds::default(),
    );
    let outcome = promoter
        .consider(Slot::Scalp, candidate, Mode::Live)
        .expect("consider");

    match outcome {
        PromotionOutcome::AwaitingTwoAgentApproval { votes_cast, .. } => assert_eq!(votes_cast, 1),
        other => panic!("one agent voting twice must still be one vote, got {other:?}"),
    }
}
