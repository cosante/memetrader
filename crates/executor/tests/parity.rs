//! Execution parity: given the same [`types::TradeIntent`],
//! [`executor::PaperBackend`] and [`executor::LiveBackend`] must
//! derive the identical [`executor::OrderIntent`] before doing
//! anything backend-specific. Both backends use
//! [`executor::Executor::build_intent`]'s default implementation
//! (neither overrides it) — this test is the regression guard: if a
//! future change ever overrides one backend's `build_intent` to
//! quietly apply a backend-specific transform (a different slippage
//! default, a silently rounded notional), this test catches the
//! divergence immediately.

use std::sync::Arc;

use solana_pubkey::Pubkey;

use executor::live_backend::TxBuilder;
use executor::{
    Executor, ExecutorResult, LiveBackend, LiveSentinelPath, OrderIntent, PaperBackend,
};
use lander::{LandRequest, LanderResult};
use simulate::FeePlan;
use types::{
    AgentId, Explanation, Lamports, Mint, Mode, Side, TokenProgramKind, TradeIntent, UsdMicros,
    Venue,
};

struct NeverCalledTxBuilder;
impl TxBuilder for NeverCalledTxBuilder {
    fn build(&self, _intent: &OrderIntent) -> ExecutorResult<ix::compose::BuiltTx> {
        panic!("not needed for build_intent-only parity check")
    }
}

struct NeverCalledLander;
#[async_trait::async_trait]
impl lander::Lander for NeverCalledLander {
    async fn land(&self, _request: LandRequest) -> LanderResult<lander::LandResult> {
        panic!("not needed for build_intent-only parity check")
    }
}

fn sample_trade() -> TradeIntent {
    TradeIntent {
        id: types::IntentId::new(),
        agent: AgentId::ClaudeCode,
        mode: Mode::Live,
        venue: Venue::Pump,
        mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
        side: Side::Buy,
        amount_lamports: Lamports::from_sol(0.05).unwrap(),
        max_slippage_bps: 150,
        reason: Explanation::new("parity test"),
    }
}

#[test]
fn paper_and_live_backends_build_an_identical_order_intent_from_the_same_trade() {
    let paper = PaperBackend::new(
        Venue::Pump,
        UsdMicros::from_usd(1000.0).unwrap(),
        papertrade::CostModel::conservative_default(),
    );
    let live = LiveBackend::new(
        LiveSentinelPath::new("/tmp/does-not-matter-for-this-test/LIVE"),
        Arc::new(NeverCalledLander),
        Arc::new(NeverCalledTxBuilder),
        "default",
        FeePlan::none(),
        lander::RacePlan::default(),
    );

    let trade = sample_trade();
    let paper_intent = paper.build_intent(&trade);
    let live_intent = live.build_intent(&trade);

    assert_eq!(paper_intent, live_intent);
}

#[test]
fn parity_holds_across_several_distinct_trades_not_just_one() {
    let paper = PaperBackend::new(
        Venue::Pump,
        UsdMicros::from_usd(1000.0).unwrap(),
        papertrade::CostModel::conservative_default(),
    );
    let live = LiveBackend::new(
        LiveSentinelPath::new("/tmp/does-not-matter-for-this-test/LIVE"),
        Arc::new(NeverCalledLander),
        Arc::new(NeverCalledTxBuilder),
        "default",
        FeePlan::none(),
        lander::RacePlan::default(),
    );

    for side in [Side::Buy, Side::Sell] {
        let mut trade = sample_trade();
        trade.side = side;
        trade.amount_lamports = Lamports::from_sol(0.2).unwrap();
        trade.max_slippage_bps = 300;
        assert_eq!(paper.build_intent(&trade), live.build_intent(&trade));
    }
}
