//! `tests/kelly_fraction.rs`: full Kelly is refused; only a configured
//! fraction is used. Paper-only fixtures — no network call, no key,
//! no mainnet program id, no broadcast.

mod common;

use std::sync::Arc;

use portfolio::DefaultPortfolio;
use positions::{DefaultPositionManager, PositionManager};
use sizing::{Book, CompoundingState, Fraction, KellyEstimate, KellySizer, Sizer, SizingError};

use common::{fixture_mint, fixture_policy, fixture_signal, usd};

#[test]
fn constructing_a_kelly_sizer_at_exactly_full_kelly_is_refused() {
    let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
    let result = KellySizer::new(
        estimate,
        Fraction::new(1.0).unwrap(),
        CompoundingState::disabled(usd(1_000.0)),
    );
    assert!(matches!(result, Err(SizingError::FullKellyRefused { .. })));
}

#[test]
fn constructing_a_kelly_sizer_above_the_half_kelly_ceiling_is_also_refused() {
    let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
    let result = KellySizer::new(
        estimate,
        Fraction::new(0.75).unwrap(),
        CompoundingState::disabled(usd(1_000.0)),
    );
    assert!(matches!(result, Err(SizingError::FullKellyRefused { .. })));
}

#[test]
fn only_the_configured_fraction_of_the_full_kelly_edge_is_ever_applied() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    // win_rate=0.6, payoff_ratio=2.0 -> full kelly = 0.6 - 0.4/2.0 = 0.4.
    let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
    let configured_fraction = Fraction::new(0.25).unwrap();
    let sizer = KellySizer::new(
        estimate,
        configured_fraction,
        CompoundingState::disabled(usd(1_000.0)),
    )
    .unwrap();

    // Owner caps set far above anything this test asks for.
    let policy = fixture_policy(1_000.0, 200.0, 10);

    let decision = sizer.size(&fixture_signal(mint), &book, &policy).unwrap();

    // Applied fraction: 0.4 (full kelly) * 0.25 (configured) = 0.1 of
    // equity -> $100 of a $1,000 book. Never 0.4 * $1,000 = $400,
    // which would be applying full kelly directly.
    assert!((decision.base_fraction.value() - 0.1).abs() < 1e-9);
    assert_eq!(decision.requested_usd_micros, usd(100.0));
    assert_eq!(decision.capped_usd_micros, usd(100.0));
}

#[test]
fn a_negative_declared_edge_sizes_to_zero_never_a_short_this_crate_invented() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());

    // win_rate=0.4, payoff_ratio=1.0 -> full kelly = 0.4 - 0.6/1.0 = -0.2 -> 0.0.
    let estimate = KellyEstimate::new(0.4, 1.0).unwrap();
    let sizer = KellySizer::new(
        estimate,
        Fraction::new(0.5).unwrap(),
        CompoundingState::disabled(usd(1_000.0)),
    )
    .unwrap();

    let policy = fixture_policy(1_000.0, 200.0, 10);
    let decision = sizer.size(&fixture_signal(mint), &book, &policy).unwrap();

    assert_eq!(decision.base_fraction.value(), 0.0);
    assert_eq!(decision.capped_usd_micros, usd(0.0));
}

#[test]
fn a_thin_sample_size_shrinks_the_applied_fraction_below_a_fully_trusted_declaration() {
    let mint = fixture_mint();
    let position_manager: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let book_view = DefaultPortfolio::new(Arc::clone(&position_manager), usd(1_000.0));
    let book = Book::new(&book_view, position_manager.as_ref());
    let policy = fixture_policy(1_000.0, 200.0, 10);

    let trusted = KellyEstimate::new(0.6, 2.0).unwrap();
    let thin_sample = KellyEstimate::new(0.6, 2.0).unwrap().with_sample_size(5);

    let configured_fraction = Fraction::new(0.25).unwrap();
    let trusted_sizer = KellySizer::new(
        trusted,
        configured_fraction,
        CompoundingState::disabled(usd(1_000.0)),
    )
    .unwrap();
    let thin_sizer = KellySizer::new(
        thin_sample,
        configured_fraction,
        CompoundingState::disabled(usd(1_000.0)),
    )
    .unwrap();

    let trusted_decision = trusted_sizer
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();
    let thin_decision = thin_sizer
        .size(&fixture_signal(mint), &book, &policy)
        .unwrap();

    assert!(thin_decision.capped_usd_micros.0 < trusted_decision.capped_usd_micros.0);
}
