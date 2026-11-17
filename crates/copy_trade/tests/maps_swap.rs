//! FP-28 acceptance: a leader swap fixture becomes a sized intent.

use chrono::Utc;
use copy_trade::{CopyEngine, DefaultCopyEngine, LeaderAllowlist, LeaderWallet};
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Mode, Side, TokenProgramKind, UsdMicros, Venue};

fn leader_swap_fixture() -> ingest::TradeUpdate {
    ingest::TradeUpdate {
        venue: Venue::Pump,
        mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
        side: Side::Buy,
        signature: "real-leader-signature".to_string(),
        trader: Some("leader-wallet-1".to_string()),
        sol_lamports: Some(5_000_000_000),
        token_amount: None,
        slot: 42,
        observed_at: Utc::now(),
    }
}

#[test]
fn a_leader_swap_fixture_becomes_a_sized_paper_intent() {
    let engine = DefaultCopyEngine::new(
        LeaderAllowlist::new([LeaderWallet::new("leader-wallet-1", "Alpha caller")]),
        Box::new(sizing::FixedSizer::fraction_of_equity(
            sizing::Fraction::new(0.02).unwrap(),
            sizing::CompoundingState::disabled(UsdMicros::ZERO),
        )),
    );

    let positions = std::sync::Arc::new(positions::DefaultPositionManager::new());
    let portfolio =
        portfolio::DefaultPortfolio::new(positions.clone(), UsdMicros::from_usd(20_000.0).unwrap());
    let book = sizing::Book::new(&portfolio, positions.as_ref());
    let sizing_policy = sizing::SizingPolicy {
        caps: policy::Caps::conservative_default(),
        sol_usd_price_usd_micros: UsdMicros::from_usd(150.0).unwrap(),
    };

    let swap = leader_swap_fixture();
    let fill = engine
        .consider(&swap, &book, &sizing_policy)
        .expect("consider should not error")
        .expect("an allowlisted leader's swap must map to a copy fill");

    assert_eq!(fill.leader_address, "leader-wallet-1");
    assert_eq!(fill.source_signature, swap.signature);
    assert_eq!(
        fill.intent.mode,
        Mode::Paper,
        "mirrors are always paper, never live"
    );
    assert_eq!(fill.intent.venue, swap.venue);
    assert_eq!(fill.intent.mint, swap.mint);
    assert_eq!(fill.intent.side, swap.side);
    assert!(
        fill.intent.amount_lamports.0 > 0,
        "a real allowlisted swap with real caps room must size to something nonzero"
    );
}
