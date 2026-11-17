//! A published alpha becomes a runnable strategy: `PromotedStrategy`
//! wraps an `alpha::AlphaCandidate` and emits a real `StrategySignal`
//! driven only by the candidate's own already-computed score.

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use strategy::promoted::PromotedStrategy;
use strategy::{EngineConfig, Strategy};
use types::{Mint, Side, StrategyId, TokenProgramKind};

#[path = "common/mod.rs"]
mod common;

fn candidate() -> alpha::AlphaCandidate {
    alpha::AlphaCandidate {
        id: types::AlphaId::new(),
        name: "integration_candidate".to_string(),
        feature_set_name: "fs".to_string(),
        ic_report: alpha::IcReport {
            ic: 0.5,
            n: 200,
            walk_forward_ics: vec![0.5],
            mean_walk_forward_ic: 0.5,
        },
        published_at: Utc::now(),
    }
}

#[test]
fn a_published_alpha_candidate_runs_as_a_strategy() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let candidate = candidate();

    let strategy = PromotedStrategy {
        id: StrategyId::new(),
        candidate: candidate.clone(),
    };

    let config = EngineConfig::default();
    let mut fixture = common::Fixture::new();
    fixture.candidate_mints.push(mint);
    let mut per_mint = std::collections::HashMap::new();
    per_mint.insert(mint, -0.8);
    fixture.alpha_scores.insert(candidate.id, per_mint);

    let ctx = fixture.context(&config);
    let signals = strategy.evaluate(&ctx).unwrap();

    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].side, Side::Sell);
    assert!(signals[0].confidence > 0.0);
}
