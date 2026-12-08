//! `executor`: one execution interface, two backends.
//!
//! [`PaperBackend`] simulates a fill through `papertrade`'s own
//! [`papertrade::PaperAccount`] — the exact fill-simulation code every
//! other paper run in this workspace shares. [`LiveBackend`] builds a
//! real venue transaction (via a caller-supplied [`TxBuilder`], so this
//! crate never has to solve per-venue instruction construction itself)
//! and lands it through this workspace's existing `lander::Lander` —
//! the exact same `kill check -> idempotency -> policy caps -> sim ->
//! sign -> send -> confirm -> audit` pipeline every other live send in
//! this workspace already goes through.
//!
//! **The one extra gate only this crate adds**:
//! [`LiveBackend::execute`] refuses to call `lander::Lander::land` at
//! all — no tx build beyond what [`Executor::build_intent`] already
//! did, no sim, no sign, no send — unless
//! [`live_sentinel::LiveSentinelPath::exists`] is true *at that exact
//! call*, re-checked every single time. See `tests/live_gate.rs` for
//! the proof, at two levels: a direct mock-`Lander` call count, and a
//! real `lander::pipeline::DefaultLander` wired to a `wiremock` RPC
//! server with zero registered routes, asserting it received zero
//! requests.
//!
//! **Execution parity**: both backends derive their order from a
//! [`types::TradeIntent`] through the exact same pure function,
//! [`intent::order_intent_from_trade`] — see `tests/parity.rs`.

#![forbid(unsafe_code)]

pub mod error;
pub mod intent;
pub mod live_backend;
pub mod live_sentinel;
pub mod paper_backend;

pub use error::{ExecutorError, ExecutorResult};
pub use intent::{order_intent_from_trade, OrderIntent};
pub use live_backend::LiveBackend;
pub use live_sentinel::LiveSentinelPath;
pub use paper_backend::PaperBackend;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use types::TradeIntent;

/// Everything a backend needs beyond the [`TradeIntent`] itself to
/// actually execute it. [`LiveBackend`] ignores the price fields
/// entirely (a real send is sized in lamports already, on-chain,
/// never from a caller-supplied price) — they exist for
/// [`PaperBackend`]'s fill simulation, which needs real prices to mark
/// a fill against, exactly like every other `papertrade` run in this
/// workspace needs a real tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExecutionContext {
    /// The mint's current USD price — what `papertrade`'s own
    /// `MarketTick::price_usd` would carry for this instant.
    pub mint_price_usd: f64,
    /// SOL's current USD price, needed only to convert
    /// `OrderIntent::amount_lamports` (SOL-denominated) into the
    /// USD notional `papertrade::PaperAccount::buy` spends from —
    /// `LiveBackend` never touches this field; a real buy is sized in
    /// lamports on-chain, no USD conversion involved.
    pub sol_usd_price: f64,
    pub now: DateTime<Utc>,
}

/// What one [`Executor::execute`] call produced.
#[derive(Debug, Clone)]
pub enum ExecutionReceipt {
    Paper(paper_backend::PaperFillReceipt),
    Live(Box<lander::LandResult>),
}

#[async_trait]
pub trait Executor: Send + Sync {
    /// The one, shared conversion every backend uses — never
    /// overridden per-backend; see `tests/parity.rs`.
    fn build_intent(&self, trade: &TradeIntent) -> OrderIntent {
        order_intent_from_trade(trade)
    }

    async fn execute(
        &self,
        trade: &TradeIntent,
        ctx: ExecutionContext,
    ) -> ExecutorResult<ExecutionReceipt>;

    fn backend_name(&self) -> &'static str;
}
