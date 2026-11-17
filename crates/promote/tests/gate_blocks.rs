//! FP-21 acceptance: a weak candidate is not promoted.

use promote::{DefaultPromoter, Promoter, PromotionGate, PromotionOutcome, Slot};
use types::{AlphaId, Mode, StrategyId, UsdMicros};

fn open_store() -> (tempfile::TempDir, storage::Db) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = storage::open(dir.path().join("gate_blocks.redb")).expect("open store");
    (dir, db)
}

#[test]
fn gate_blocks_a_weak_candidate() {
    let (_dir, db) = open_store();
    let mut promoter = DefaultPromoter::new(
        &db,
        PromotionGate::default(),
        policy::VoteThresholds::default(),
    );

    let weak = promote::CandidateEvidence {
        alpha_id: AlphaId::new(),
        strategy_id: StrategyId::new(),
        // Below the default gate's min_mean_walk_forward_ic (0.05).
        mean_walk_forward_ic: 0.001,
        paper_pnl_usd_micros: UsdMicros(1_000_000),
        trade_count: 100,
        max_drawdown: 0.02,
    };

    let outcome = promoter
        .consider(Slot::Scalp, weak, Mode::Paper)
        .expect("consider should not error for a paper target");

    match outcome {
        PromotionOutcome::Blocked { reasons, .. } => {
            assert!(
                !reasons.is_empty(),
                "a blocked outcome always names a reason"
            );
        }
        other => panic!("a weak candidate must never be promoted, got {other:?}"),
    }
    assert!(
        promoter.champion(Slot::Scalp).is_none(),
        "a blocked candidate must never become the slot's champion"
    );
}
