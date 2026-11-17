//! Trailing stop ratchets and exits, through the full
//! `DefaultPositionManager` facade: `apply_mark` ratchets the stop (a
//! mutation), `evaluate_exits` reports the trigger (a read), exactly
//! the split documented in `exits.rs`.

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Side, TokenProgramKind, UsdMicros, Venue};

use positions::{
    DefaultPositionManager, ExitReason, Mark, MarkKind, PositionManager, TrailingStop,
};

fn usd(v: f64) -> UsdMicros {
    UsdMicros::from_usd(v).unwrap()
}

fn fixture_mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn a_rising_mark_ratchets_the_stop_up_without_triggering() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            Some(TrailingStop::new(Side::Buy, 1_000, usd(1.0))), // 10% trail
            None,
        )
        .unwrap();

    let after_rise = manager
        .apply_mark(managed.position.id, Mark::new(usd(2.0), MarkKind::Mid, 0))
        .unwrap();
    // Extreme ratcheted to 2.0; stop now sits at 1.8. No trigger yet.
    assert_eq!(
        after_rise.trailing_stop.unwrap().extreme_usd_micros,
        usd(2.0)
    );
    assert!(manager.evaluate_exits(Utc::now()).unwrap().is_empty());
}

#[test]
fn a_pullback_past_the_ratcheted_stop_triggers_a_trailing_stop_exit() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            Some(TrailingStop::new(Side::Buy, 1_000, usd(1.0))),
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(2.0), MarkKind::Mid, 0))
        .unwrap();
    // Pull back to exactly the ratcheted 1.8 stop.
    manager
        .apply_mark(managed.position.id, Mark::new(usd(1.8), MarkKind::Mid, 0))
        .unwrap();

    let intents = manager.evaluate_exits(Utc::now()).unwrap();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].reason, ExitReason::TrailingStop);
}

#[test]
fn a_dip_that_never_crosses_the_stop_never_un_ratchets_or_triggers() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            Some(TrailingStop::new(Side::Buy, 1_000, usd(1.0))),
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(2.0), MarkKind::Mid, 0))
        .unwrap();
    let after_dip = manager
        .apply_mark(managed.position.id, Mark::new(usd(1.9), MarkKind::Mid, 0))
        .unwrap();

    // Extreme stays at 2.0 (never moves backward on a dip).
    assert_eq!(
        after_dip.trailing_stop.unwrap().extreme_usd_micros,
        usd(2.0)
    );
    assert!(manager.evaluate_exits(Utc::now()).unwrap().is_empty());
}

#[test]
fn a_short_trailing_stop_ratchets_down_and_triggers_on_a_rise() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::ApexOmni,
            fixture_mint(),
            Side::Short,
            1_000,
            usd(1.0),
            None,
            Some(TrailingStop::new(Side::Short, 1_000, usd(1.0))),
            None,
        )
        .unwrap();

    manager
        .apply_mark(managed.position.id, Mark::new(usd(0.5), MarkKind::Mid, 0))
        .unwrap();
    // Stop now sits at 0.55 (10% above the new 0.5 low). A rise to 0.55
    // triggers.
    let intents_before = manager.evaluate_exits(Utc::now()).unwrap();
    assert!(intents_before.is_empty());

    manager
        .apply_mark(managed.position.id, Mark::new(usd(0.55), MarkKind::Mid, 0))
        .unwrap();
    let intents = manager.evaluate_exits(Utc::now()).unwrap();
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].reason, ExitReason::TrailingStop);
}
