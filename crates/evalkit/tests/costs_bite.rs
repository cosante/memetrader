//! A strategy with zero real edge (random-ish churn around a flat price)
//! must not come out ahead once fees, slippage, and failed-tx costs are
//! applied — proves `evalkit`'s cost model is actually biting, not a
//! decorative field nobody reads.

use chrono::{Duration, Utc};
use papertrade::{AccountView, CostModel, MarketTick, Strategy, StrategyAction};
use types::{UsdMicros, Venue};

/// Buys and sells on alternating ticks regardless of price — pure churn,
/// no information edge at all.
struct ChurnStrategy {
    want_buy: bool,
}

impl Strategy for ChurnStrategy {
    fn name(&self) -> &str {
        "zero_edge_churn"
    }

    fn on_tick(&mut self, _tick: &MarketTick, account: &AccountView) -> StrategyAction {
        let action = if self.want_buy && account.position_token_amount == 0 {
            StrategyAction::Buy {
                fraction_of_cash: 1.0,
            }
        } else if !self.want_buy && account.position_token_amount > 0 {
            StrategyAction::Sell {
                fraction_of_position: 1.0,
            }
        } else {
            StrategyAction::Hold
        };
        self.want_buy = !self.want_buy;
        action
    }
}

#[test]
fn zero_edge_strategy_loses_to_costs_on_a_flat_market() {
    let mint = solana_pubkey::Pubkey::new_unique().to_string();
    let base = Utc::now();
    let ticks: Vec<MarketTick> = (0..40)
        .map(|i| MarketTick {
            mint: mint.clone(),
            price_usd: 1.0,
            observed_at: base + Duration::seconds(i),
        })
        .collect();

    let report = evalkit::run_backtest(
        Box::new(ChurnStrategy { want_buy: true }),
        &ticks,
        Venue::Jupiter,
        UsdMicros::from_usd(1_000.0).unwrap(),
        CostModel::conservative_default(),
        99,
    )
    .unwrap();

    assert!(
        report.trade_count > 0,
        "the strategy should have actually traded"
    );
    assert!(
        report.ending_equity_usd < 1_000.0,
        "flat-price churn should lose money to fees/slippage/tips, got equity {}",
        report.ending_equity_usd
    );

    let scored = evalkit::score(&report);
    assert!(
        scored.pnl_usd < 0.0,
        "scored net P&L should be negative, got {}",
        scored.pnl_usd
    );
}
