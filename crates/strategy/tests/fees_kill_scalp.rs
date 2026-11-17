//! A scalp whose edge is inside fees emits no intent — checked both at
//! the `Strategy::evaluate` level and through the full engine tick.

use std::sync::Arc;

use sizing::{CompoundingState, FixedSizer, Fraction};
use solana_sdk::pubkey::Pubkey;
use strategy::scalp::{ScalpCandidate, ScalpStrategy};
use strategy::{DefaultEngine, EngineConfig, Strategy, StrategyEngine, StrategyRegistry};
use types::{Mint, Side, StrategyId, TokenProgramKind, UsdMicros};

#[path = "common/mod.rs"]
mod common;

#[test]
fn an_edge_inside_the_fee_floor_emits_no_signal() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let strategy = ScalpStrategy {
        id: StrategyId::new(),
        candidates: vec![ScalpCandidate {
            mint,
            estimated_edge_bps: 80,
            side: Side::Buy,
        }],
    };
    let config = EngineConfig {
        fee_bps_round_trip: 100,
        ..EngineConfig::default()
    };
    let fixture = common::Fixture::new();
    let ctx = fixture.context(&config);

    assert!(strategy.evaluate(&ctx).unwrap().is_empty());
}

#[test]
fn an_edge_inside_the_fee_floor_produces_no_intent_through_the_full_engine() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let strategy = Arc::new(ScalpStrategy {
        id: StrategyId::new(),
        candidates: vec![ScalpCandidate {
            mint,
            estimated_edge_bps: 80,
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

    assert!(engine.tick(&ctx).unwrap().is_empty());
}
