//! Labels subtract fees and tips: a flat price with real fees on both
//! legs must be a negative forward return, never zero or positive.

use alpha::build_label;
use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use types::{Mint, TokenProgramKind, UsdMicros};

fn mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn fees_on_both_legs_make_a_flat_price_a_loss() {
    let entry = UsdMicros::from_usd(50.0).unwrap();
    let exit = UsdMicros::from_usd(50.0).unwrap();

    let label = build_label(mint(), Utc::now(), entry, exit, 100, 100).unwrap();

    assert!(label.forward_return < 0.0);
}

#[test]
fn zero_fees_on_a_flat_price_is_exactly_zero() {
    let entry = UsdMicros::from_usd(50.0).unwrap();
    let exit = UsdMicros::from_usd(50.0).unwrap();

    let label = build_label(mint(), Utc::now(), entry, exit, 0, 0).unwrap();

    assert!((label.forward_return).abs() < 1e-9);
}
