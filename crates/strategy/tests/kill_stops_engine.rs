//! Kill switch: no execute intents, even when a strategy's own signal
//! is strong and well inside every fee/confidence gate.

use std::sync::Arc;

use sizing::{CompoundingState, FixedSizer, Fraction};
use solana_sdk::pubkey::Pubkey;
use strategy::scalp::{ScalpCandidate, ScalpStrategy};
use strategy::{DefaultEngine, EngineConfig, StrategyEngine, StrategyRegistry};
use types::{Mint, Side, StrategyId, TokenProgramKind, UsdMicros};

#[path = "common/mod.rs"]
mod common;

#[test]
fn a_tripped_kill_switch_drops_every_intent_regardless_of_signal_strength() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let strategy = Arc::new(ScalpStrategy {
        id: StrategyId::new(),
        candidates: vec![ScalpCandidate {
            mint,
            estimated_edge_bps: 1_000,
            side: Side::Buy,
        }],
    });
    let registry = StrategyRegistry::new().register(strategy);
    let sizer = Box::new(FixedSizer::fraction_of_equity(
        Fraction::new(0.05).unwrap(),
        CompoundingState::disabled(UsdMicros::ZERO),
    ));
    let engine = DefaultEngine::new(registry, sizer, 50);

    let config = EngineConfig {
        min_confidence: 0.0,
        fee_bps_round_trip: 100,
        ..EngineConfig::default()
    };

    // Not tripped: the engine must produce a real intent.
    let fixture = common::Fixture::new();
    let ctx = fixture.context(&config);
    assert_eq!(engine.tick(&ctx).unwrap().len(), 1);

    // Tripped: the exact same signal must produce nothing.
    let tripped_fixture = common::Fixture::new().with_kill_tripped(true);
    let tripped_ctx = tripped_fixture.context(&config);
    assert!(engine.tick(&tripped_ctx).unwrap().is_empty());
}
