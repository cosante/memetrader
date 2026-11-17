//! Every signal has an explanation: an engine tick's resulting intents
//! each carry a non-empty `reason.summary`, traceable back to the
//! strategy signal that produced them.

use std::sync::Arc;

use sizing::{CompoundingState, FixedSizer, Fraction};
use solana_sdk::pubkey::Pubkey;
use strategy::scalp::{ScalpCandidate, ScalpStrategy};
use strategy::{DefaultEngine, EngineConfig, StrategyEngine, StrategyRegistry};
use types::{Mint, Side, StrategyId, TokenProgramKind, UsdMicros};

#[path = "common/mod.rs"]
mod common;

#[test]
fn every_emitted_intent_carries_a_non_empty_explanation() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let strategy = Arc::new(ScalpStrategy {
        id: StrategyId::new(),
        candidates: vec![ScalpCandidate {
            mint,
            estimated_edge_bps: 500,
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
    let fixture = common::Fixture::new();
    let ctx = fixture.context(&config);

    let intents = engine.tick(&ctx).unwrap();
    assert_eq!(intents.len(), 1);
    assert!(!intents[0].reason.summary.is_empty());
    assert!(!intents[0].reason.reasons.is_empty());
}
