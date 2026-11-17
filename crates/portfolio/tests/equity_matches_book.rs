//! Equity equals cash plus marked positions after fees — exercised
//! through the real `DefaultPortfolio` + `DefaultPositionManager`
//! pair, not just `equity::Equity`'s own unit tests.

use std::sync::Arc;

use portfolio::{DefaultPortfolio, PortfolioView};
use positions::{DefaultPositionManager, Mark, MarkKind, PositionManager};
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Side, UsdMicros, Venue};

fn mint() -> Mint {
    Mint::legacy(Pubkey::new_unique())
}

#[test]
fn equity_with_no_open_positions_is_exactly_cash() {
    let pm: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let portfolio = DefaultPortfolio::new(Arc::clone(&pm), UsdMicros::from_usd(2_500.0).unwrap());

    let equity = portfolio.equity().unwrap();
    assert_eq!(
        equity.total_usd_micros().unwrap(),
        UsdMicros::from_usd(2_500.0).unwrap()
    );
}

#[test]
fn equity_on_a_still_open_position_reflects_a_booked_fee_even_at_a_flat_mark() {
    // `positions::PositionManager::open_positions()` only ever returns
    // positions that are still open (by design — see `book.rs`'s own
    // two-index doc comment), and `portfolio` has no cash ledger of
    // its own, so a *closed* position's realized P&L only reaches
    // this crate's equity once something downstream (a future
    // `strategy`/`monetization` crate) credits/debits `set_cash`
    // accordingly. What this crate itself can and must get right
    // today is: an open position's booked fee pulls equity below cash
    // immediately, at an otherwise-flat mark, fee alone, no price
    // move at all.
    let pm: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let portfolio = DefaultPortfolio::new(Arc::clone(&pm), UsdMicros::from_usd(1_000.0).unwrap());

    let managed = pm
        .open(
            Venue::Pump,
            mint(),
            Side::Buy,
            1_000,
            UsdMicros::from_usd(1.0).unwrap(),
            None,
            None,
            None,
        )
        .unwrap();
    pm.record_fee(
        managed.position.id,
        &types::FeeLine {
            label: "test-fee".to_string(),
            amount_usd_micros: UsdMicros::from_usd(50.0).unwrap(),
        },
    )
    .unwrap();
    pm.apply_mark(
        managed.position.id,
        Mark::new(UsdMicros::from_usd(1.0).unwrap(), MarkKind::Mid, 0),
    )
    .unwrap();

    let equity = portfolio.equity().unwrap();
    assert!(equity.total_usd_micros().unwrap() < UsdMicros::from_usd(1_000.0).unwrap());
}

#[test]
fn equity_reflects_an_unrealized_gain_at_the_latest_mark() {
    let pm: Arc<dyn PositionManager> = Arc::new(DefaultPositionManager::new());
    let portfolio = DefaultPortfolio::new(Arc::clone(&pm), UsdMicros::from_usd(0.0).unwrap());

    let managed = pm
        .open(
            Venue::Jupiter,
            mint(),
            Side::Buy,
            2_000,
            UsdMicros::from_usd(1.0).unwrap(),
            None,
            None,
            None,
        )
        .unwrap();
    pm.apply_mark(
        managed.position.id,
        Mark::new(UsdMicros::from_usd(1.5).unwrap(), MarkKind::Mid, 0),
    )
    .unwrap();

    let equity = portfolio.equity().unwrap();
    // 2000 tokens * $0.5 unrealized gain = $1000, on top of $0 cash.
    assert_eq!(
        equity.total_usd_micros().unwrap(),
        UsdMicros::from_usd(1_000.0).unwrap()
    );
}
