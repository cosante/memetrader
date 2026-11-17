//! FP-21 acceptance: a drawdown breach rolls a slot back to the last
//! champion, not to an empty slot and not to a "next best" guess.

use chrono::Utc;
use promote::{
    rollback::drawdown_breached, DefaultPromoter, Promoter, PromotionGate, PromotionOutcome, Slot,
};
use types::{AlphaId, Mode, StrategyId, UsdMicros};

fn open_store() -> (tempfile::TempDir, storage::Db) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = storage::open(dir.path().join("rollback_drawdown.redb")).expect("open store");
    (dir, db)
}

fn evidence(ic: f64, max_drawdown: f64) -> promote::CandidateEvidence {
    promote::CandidateEvidence {
        alpha_id: AlphaId::new(),
        strategy_id: StrategyId::new(),
        mean_walk_forward_ic: ic,
        paper_pnl_usd_micros: UsdMicros(1_000_000),
        trade_count: 100,
        max_drawdown,
    }
}

#[test]
fn a_drawdown_breach_rolls_back_to_the_last_champion() {
    let (_dir, db) = open_store();
    let mut promoter = DefaultPromoter::new(
        &db,
        PromotionGate::default(),
        policy::VoteThresholds::default(),
    );

    // The first, modest champion.
    let first = evidence(0.1, 0.02);
    let first_strategy_id = first.strategy_id;
    let outcome = promoter
        .consider(Slot::Scalp, first, Mode::Paper)
        .expect("first promotion");
    assert!(matches!(outcome, PromotionOutcome::Promoted(_)));

    // A stronger challenger takes the slot.
    let second = evidence(0.3, 0.02);
    let second_strategy_id = second.strategy_id;
    let outcome = promoter
        .consider(Slot::Scalp, second, Mode::Paper)
        .expect("second, stronger promotion");
    assert!(matches!(outcome, PromotionOutcome::Promoted(_)));
    assert_eq!(
        promoter.champion(Slot::Scalp).unwrap().strategy_id,
        second_strategy_id
    );

    // Now the current champion's live drawdown breaches the gate's ceiling.
    let observed_drawdown = 0.9;
    assert!(drawdown_breached(
        observed_drawdown,
        PromotionGate::default().max_drawdown
    ));

    let rollback = promoter
        .rollback(Slot::Scalp, "max drawdown breached")
        .expect("rollback should not error")
        .expect("a champion existed to roll back");

    assert_eq!(rollback.slot, Slot::Scalp);
    assert_eq!(rollback.rolled_back_from, second_strategy_id);
    assert_eq!(rollback.rolled_back_to, Some(first_strategy_id));
    assert_eq!(
        promoter.champion(Slot::Scalp).unwrap().strategy_id,
        first_strategy_id,
        "the slot must be running the last champion again, not sit empty"
    );
    assert!(Utc::now() >= rollback.at);
}
