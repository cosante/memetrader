//! A zero-edge strategy is not profitable after costs: alternating
//! buy/sell on a flat price series has zero raw edge, and a real
//! `CostModel` must push its total return below zero.

use backtest::{Backtester, CostModel, DefaultBacktester, Replay, Tick};
use chrono::{Duration, Utc};
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Side, TokenProgramKind};

struct AlternatingNoEdge;
impl Replay for AlternatingNoEdge {
    fn decide(&self, history: &[Tick]) -> Option<Side> {
        if history.len().is_multiple_of(2) {
            Some(Side::Buy)
        } else {
            Some(Side::Sell)
        }
    }
}

fn flat_ticks(mint: Mint, n: usize) -> Vec<Tick> {
    let start = Utc::now();
    (0..n)
        .map(|i| Tick {
            mint,
            price_usd: 1.0,
            observed_at: start + Duration::minutes(i as i64),
        })
        .collect()
}

#[test]
fn a_zero_edge_strategy_loses_money_after_real_costs() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let ticks = flat_ticks(mint, 20);

    let cost_model = CostModel {
        fee_bps: 30,
        tip_bps: 10,
        impact_bps: 10,
    };

    let backtester = DefaultBacktester;
    let report = backtester
        .run(&ticks, &AlternatingNoEdge, &cost_model)
        .unwrap();

    assert!(report.trade_count > 0);
    assert!(
        report.total_return < 0.0,
        "a zero-edge strategy must lose to real costs"
    );
}

#[test]
fn the_same_zero_edge_strategy_is_flat_with_zero_costs() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let ticks = flat_ticks(mint, 20);

    let backtester = DefaultBacktester;
    let report = backtester
        .run(&ticks, &AlternatingNoEdge, &CostModel::zero())
        .unwrap();

    assert!((report.total_return).abs() < 1e-9);
}
