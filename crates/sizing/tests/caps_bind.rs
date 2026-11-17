//! `tests/caps_bind.rs`: size never exceeds the owner cap. Paper-only
//! fixtures throughout — no network call, no key, no mainnet program
//! id, no broadcast.

mod common;

use std::sync::Arc;

use portfolio::DefaultPortfolio;
use positions::{DefaultPositionManager, PositionManager};
use sizing::{Book, CompoundingState, FixedSizer, Fraction, Sizer};

use common::{fixture_mint, fixture_policy, fixture_signal, usd};

#[test]
fn asking_for_the_whole_book_is_clamped_to_the_owner_lamports_cap() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    // Ask for 100% of a $1,000,000 book.
    let sizer = FixedSizer::fraction_of_equity(
        Fraction::new(1.0).unwrap(),
        CompoundingState::disabled(usd(1_000_000.0)),
    );

    // Owner cap: 1 SOL at $200/SOL = $200, far under the $1,000,000 ask.
    let policy = fixture_policy(1.0, 200.0, 10);

    let decision = sizer.size(&fixture_signal(mint), &book, &policy).unwrap();

    assert_eq!(decision.capped_usd_micros, usd(200.0));
    assert!(decision.capped_lamports.0 <= policy.caps.max_lamports_per_trade.0);
}

#[test]
fn a_request_already_under_the_cap_passes_through_unchanged() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(50_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    let sizer = FixedSizer::fraction_of_equity(
        Fraction::new(0.0002).unwrap(), // 0.0002 * 50,000 = $10
        CompoundingState::disabled(usd(50_000.0)),
    );

    // Owner cap: 1,000 SOL at $200/SOL = $200,000 — nowhere near binding.
    let policy = fixture_policy(1_000.0, 200.0, 10);

    let decision = sizer.size(&fixture_signal(mint), &book, &policy).unwrap();

    assert_eq!(decision.requested_usd_micros, usd(10.0));
    assert_eq!(decision.capped_usd_micros, usd(10.0));
}

#[test]
fn raising_the_owner_cap_raises_the_bound_itself_not_a_hardcoded_ceiling() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(10_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    let sizer = FixedSizer::fraction_of_equity(
        Fraction::new(1.0).unwrap(),
        CompoundingState::disabled(usd(10_000.0)),
    );

    let tight_policy = fixture_policy(0.01, 200.0, 10);
    let tight = sizer
        .size(&fixture_signal(mint), &book, &tight_policy)
        .unwrap();
    assert_eq!(tight.capped_usd_micros, usd(2.0));

    // Same book, same request, owner raises the cap from 0.01 SOL to
    // 1,000 SOL: the whole $10,000 book now fits.
    let raised_policy = fixture_policy(1_000.0, 200.0, 10);
    let raised = sizer
        .size(&fixture_signal(mint), &book, &raised_policy)
        .unwrap();
    assert_eq!(raised.capped_usd_micros, usd(10_000.0));
}

#[test]
fn hitting_the_open_position_cap_zeroes_the_size_regardless_of_the_lamports_cap() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());

    for _ in 0..3 {
        position_manager
            .open(
                types::Venue::Pump,
                fixture_mint(),
                types::Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
    }

    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(10_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    let sizer = FixedSizer::fraction_of_equity(
        Fraction::new(0.1).unwrap(),
        CompoundingState::disabled(usd(10_000.0)),
    );

    // max_open_positions = 3, already reached by the loop above.
    let policy = fixture_policy(1_000.0, 200.0, 3);
    let decision = sizer.size(&fixture_signal(mint), &book, &policy).unwrap();
    assert_eq!(decision.capped_usd_micros, usd(0.0));
}
