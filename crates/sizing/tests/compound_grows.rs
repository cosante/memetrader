//! `tests/compound_grows.rs`: with compounding on, equity up
//! increases size. Paper-only fixtures — no network call, no key, no
//! mainnet program id, no broadcast.

mod common;

use std::sync::Arc;

use portfolio::DefaultPortfolio;
use positions::{DefaultPositionManager, PositionManager};
use sizing::{Book, CompoundingState, FixedSizer, Fraction, Sizer};

use common::{fixture_mint, fixture_policy, fixture_signal, usd};

#[test]
fn equity_above_the_starting_baseline_grows_the_sized_amount() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    // Starting cash $1,000; equity will read $1,500 once we mark a
    // profitable position below.
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000.0));

    let managed = position_manager
        .open(
            types::Venue::Pump,
            mint,
            types::Side::Buy,
            1_000,
            usd(1.0),
            None,
            None,
            None,
        )
        .unwrap();
    position_manager
        .apply_mark(
            managed.position.id,
            positions::Mark::new(usd(1.5), positions::MarkKind::Mid, 0),
        )
        .unwrap();
    // Equity: $1,000 cash (open-order cash is still tracked separately
    // by `DefaultPortfolio`, per its own doc comment) + $500 unrealized
    // gain on the 1,000-token position = $1,500.
    let book = Book::new(&book_view, position_manager.as_ref());
    let equity = book.portfolio.equity().unwrap().total_usd_micros().unwrap();
    assert_eq!(equity, usd(1_500.0));

    let policy = fixture_policy(1_000.0, 200.0, 10);

    let compounding_on = FixedSizer::fraction_of_equity(
        Fraction::new(0.1).unwrap(),
        CompoundingState::new(usd(1_000.0), true),
    );
    let compounding_off = FixedSizer::fraction_of_equity(
        Fraction::new(0.1).unwrap(),
        CompoundingState::new(usd(1_000.0), false),
    );

    let grown = compounding_on
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();
    let flat = compounding_off
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();

    // Flat: 0.1 * $1,500 = $150. Grown: multiplier 1.5x (50% realized
    // growth over the $1,000 baseline) -> $150 * 1.5 = $225.
    assert_eq!(flat.capped_usd_micros, usd(150.0));
    assert_eq!(grown.capped_usd_micros, usd(225.0));
    assert!(grown.capped_usd_micros.0 > flat.capped_usd_micros.0);
    assert_eq!(grown.compounding_multiplier, 1.5);
    assert_eq!(flat.compounding_multiplier, 1.0);
}

#[test]
fn a_flat_book_with_compounding_enabled_sizes_the_same_as_disabled() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());
    let policy = fixture_policy(1_000.0, 200.0, 10);

    let compounding_on = FixedSizer::fraction_of_equity(
        Fraction::new(0.2).unwrap(),
        CompoundingState::new(usd(1_000.0), true),
    );

    let decision = compounding_on
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();
    assert_eq!(decision.compounding_multiplier, 1.0);
    assert_eq!(decision.capped_usd_micros, usd(200.0));
}

#[test]
fn an_underwater_book_with_compounding_enabled_never_sizes_below_the_flat_baseline() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    // Equity reads below the $1,000 starting baseline.
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(700.0));
    let book = Book::new(&book_view, position_manager.as_ref());
    let policy = fixture_policy(1_000.0, 200.0, 10);

    let compounding_on = FixedSizer::fraction_of_equity(
        Fraction::new(0.1).unwrap(),
        CompoundingState::new(usd(1_000.0), true),
    );
    let decision = compounding_on
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();

    assert_eq!(decision.compounding_multiplier, 1.0);
    // 0.1 * $700 = $70, not grown and not shrunk below the flat read.
    assert_eq!(decision.capped_usd_micros, usd(70.0));
}
