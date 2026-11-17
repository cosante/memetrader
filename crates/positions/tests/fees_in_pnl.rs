//! A round-trip with fees is not reported as profit if it is not —
//! through the full `DefaultPositionManager` facade: open, record a
//! fee/tip, close at a price that nets a tiny raw gain, and check that
//! the itemized `fees`/`tips` lines actually bite into
//! `PositionPnl::net_usd_micros`.

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use types::{FeeLine, Mint, Side, TipLine, TokenProgramKind, UsdMicros, Venue};

use positions::{DefaultPositionManager, PositionManager};

fn usd(v: f64) -> UsdMicros {
    UsdMicros::from_usd(v).unwrap()
}

fn fixture_mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn an_exact_break_even_close_with_fees_nets_a_real_loss() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            None,
            None,
        )
        .unwrap();

    manager
        .record_fee(
            managed.position.id,
            &FeeLine {
                label: "pump_fee".to_string(),
                amount_usd_micros: usd(0.75),
            },
        )
        .unwrap();
    manager
        .record_tip(
            managed.position.id,
            &TipLine {
                amount_usd_micros: usd(0.25),
                landed: true,
            },
        )
        .unwrap();

    // Exact break-even close: raw realized P&L is zero.
    let closed = manager
        .close(managed.position.id, usd(1.0), Utc::now())
        .unwrap();
    assert_eq!(closed.realized_usd_micros, UsdMicros::ZERO);

    let pnl = manager.pnl(managed.position.id).unwrap();
    assert_eq!(pnl.realized_usd_micros, UsdMicros::ZERO);
    assert_eq!(pnl.fees_usd_micros, usd(0.75));
    assert_eq!(pnl.tips_usd_micros, usd(0.25));

    let net = pnl.net_usd_micros().unwrap();
    assert!(
        net.as_usd() < 0.0,
        "a break-even round-trip that paid real fees and tips must never net positive"
    );
    assert_eq!(net, usd(-1.0));
}

#[test]
fn a_small_raw_gain_smaller_than_fees_still_nets_negative() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            None,
            None,
        )
        .unwrap();

    manager
        .record_fee(
            managed.position.id,
            &FeeLine {
                label: "jupiter_fee".to_string(),
                amount_usd_micros: usd(50.0),
            },
        )
        .unwrap();

    // Raw gain of $20 (1,000 tokens * $0.02), well below the $50 fee.
    manager
        .close(managed.position.id, usd(1.02), Utc::now())
        .unwrap();

    let pnl = manager.pnl(managed.position.id).unwrap();
    assert_eq!(pnl.realized_usd_micros, usd(20.0));
    let net = pnl.net_usd_micros().unwrap();
    assert!(
        net.as_usd() < 0.0,
        "a raw gain smaller than the fee it cost must still net negative, not positive"
    );
}

#[test]
fn a_raw_gain_larger_than_fees_and_tips_still_nets_positive() {
    let manager = DefaultPositionManager::new();
    let managed = manager
        .open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            1_000,
            usd(1.0),
            None,
            None,
            None,
        )
        .unwrap();

    manager
        .record_fee(
            managed.position.id,
            &FeeLine {
                label: "pump_fee".to_string(),
                amount_usd_micros: usd(5.0),
            },
        )
        .unwrap();
    manager
        .record_tip(
            managed.position.id,
            &TipLine {
                amount_usd_micros: usd(1.0),
                landed: true,
            },
        )
        .unwrap();

    manager
        .close(managed.position.id, usd(1.5), Utc::now())
        .unwrap();

    let pnl = manager.pnl(managed.position.id).unwrap();
    // Realized gain of $500 comfortably clears $6 of fees/tips.
    assert_eq!(pnl.realized_usd_micros, usd(500.0));
    let net = pnl.net_usd_micros().unwrap();
    assert_eq!(net, usd(494.0));
    assert!(net.as_usd() > 0.0);
}
