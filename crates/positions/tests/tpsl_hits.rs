//! TP and SL trigger on fixture marks, through the full
//! `DefaultPositionManager` facade (open -> apply_mark -> evaluate_exits),
//! not just the pure `tpsl::TpSl::evaluate` unit tests already covering
//! the comparison math itself.

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Side, TokenProgramKind, UsdMicros, Venue};

use positions::{DefaultPositionManager, ExitReason, Mark, MarkKind, PositionManager, TpSl};

fn usd(v: f64) -> UsdMicros {
    UsdMicros::from_usd(v).unwrap()
}

fn fixture_mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn a_mark_at_or_above_take_profit_emits_a_take_profit_exit_intent() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            Some(TpSl::take_profit_only(usd(2.0))),
            None,
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(2.0), MarkKind::Mid, 0))
        .unwrap();

    let intents = manager.evaluate_exits(Utc::now()).unwrap();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].position_id, managed.position.id);
    assert_eq!(intents[0].reason, ExitReason::TakeProfit);
}

#[test]
fn a_mark_at_or_below_stop_loss_emits_a_stop_loss_exit_intent() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            Some(TpSl::stop_loss_only(usd(0.5))),
            None,
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(0.4), MarkKind::Last, 0))
        .unwrap();

    let intents = manager.evaluate_exits(Utc::now()).unwrap();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].reason, ExitReason::StopLoss);
}

#[test]
fn a_mark_between_tp_and_sl_emits_no_exit_intent() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            Some(TpSl::new(Some(usd(2.0)), Some(usd(0.5)))),
            None,
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(1.2), MarkKind::Mid, 0))
        .unwrap();

    assert!(manager.evaluate_exits(Utc::now()).unwrap().is_empty());
}

#[test]
fn the_fee_assumption_can_pull_a_mark_below_its_take_profit_level() {
    // Raw mark of 2.0 would hit the TP of 2.0, but a 500bps (5%)
    // assumed exit fee brings the fee-adjusted price to 1.9 — below the
    // TP level, so no intent fires yet. This is the whole point of
    // `Mark::fee_adjusted_price`: TP/SL never fire on an optimistic,
    // fee-free quote.
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            Some(TpSl::take_profit_only(usd(2.0))),
            None,
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(2.0), MarkKind::Mid, 500))
        .unwrap();

    assert!(manager.evaluate_exits(Utc::now()).unwrap().is_empty());
}

#[test]
fn a_short_positions_tp_and_sl_are_still_evaluated_correctly_end_to_end() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::ApexOmni,
            fixture_mint(),
            Side::Short,
            1_000,
            usd(1.0),
            Some(TpSl::new(Some(usd(0.5)), Some(usd(1.5)))),
            None,
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(0.5), MarkKind::Mid, 0))
        .unwrap();

    let intents = manager.evaluate_exits(Utc::now()).unwrap();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].reason, ExitReason::TakeProfit);
}
