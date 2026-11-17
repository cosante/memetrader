//! `strategy`: the strategy engine at the center of the product.
//! Registered strategies read a [`StrategyContext`], emit
//! [`StrategySignal`]s, and the [`engine::DefaultEngine`] turns passing
//! ones into sized [`types::TradeIntent`]s — gated by fees (inside
//! each strategy), by the kill switch (`kill_hook`), and by owner caps
//! (`sizing`, called by the engine, never bypassed).
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-19-strategy.md` for the
//! full spec this crate implements.
//!
//! **Agents drive this engine; they do not bypass it with raw sends.**
//! No key, signer, or kill-switch handle lives in this crate — only a
//! plain `bool` the caller already read from a real `kill::KillSwitch`
//! (see `context::StrategyContext::kill_tripped`).

#![forbid(unsafe_code)]

mod attribution;
mod context;
mod engine;
mod error;
mod kill_hook;
mod registry;
mod scheduler;
mod signal;

#[cfg(test)]
pub(crate) mod test_support;

pub mod copy;
pub mod curve_ride;
pub mod maker_exit;
pub mod mean_revert;
pub mod momentum;
pub mod perp_basis;
pub mod promoted;
pub mod scalp;
pub mod snipe;

pub use attribution::record_pnl;
pub use context::{PerpQuote, StrategyContext};
pub use engine::DefaultEngine;
pub use error::{StrategyError, StrategyResult};
pub use kill_hook::filter_for_kill;
pub use registry::StrategyRegistry;
pub use scheduler::{Cadence, Scheduler};
pub use signal::StrategySignal;

use serde::{Deserialize, Serialize};
use types::{StrategyId, UsdMicros};

/// Engine-wide tunables every registered strategy reads out of the
/// same [`StrategyContext`] rather than hard-coding its own copy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EngineConfig {
    /// A signal below this confidence never reaches sizing.
    pub min_confidence: f64,
    /// Round-trip fee estimate in basis points, used by fee-aware
    /// strategies (`scalp`, `snipe`) to refuse to emit a signal whose
    /// own estimated edge would not survive it.
    pub fee_bps_round_trip: u32,
    /// Current SOL/USD price, needed by `sizing::SizingPolicy`'s own
    /// USD-to-lamports conversion. A caller passes whatever real price
    /// it already has on hand this tick — this crate never fetches or
    /// defaults one.
    pub sol_usd_price_usd_micros: UsdMicros,
    pub caps: policy::Caps,
    pub max_slippage_bps: u32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            min_confidence: 0.5,
            fee_bps_round_trip: 100,
            sol_usd_price_usd_micros: UsdMicros::from_usd(150.0).unwrap_or(UsdMicros::ZERO),
            caps: policy::Caps::conservative_default(),
            max_slippage_bps: 50,
        }
    }
}

/// Per-strategy realized P&L attribution, written to `storage` by
/// [`attribution::record_pnl`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrategyPnL {
    pub strategy_id: StrategyId,
    pub realized_usd_micros: UsdMicros,
    pub trade_count: u64,
}

/// One registered, runnable strategy. Implemented by every concrete
/// strategy module in this crate, and by [`promoted::PromotedStrategy`]
/// for a published `alpha::AlphaCandidate`.
pub trait Strategy: Send + Sync {
    fn id(&self) -> StrategyId;
    fn name(&self) -> &'static str;
    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>>;
}

/// Converts a [`StrategySignal`] plus an already-computed
/// [`sizing::SizeDecision`] into a real [`types::TradeIntent`].
/// Implemented by [`engine::DefaultSignalToIntent`] — kept as its own
/// trait so a future venue-specific builder can swap in without
/// touching [`engine::DefaultEngine`] itself.
pub trait SignalToIntent: Send + Sync {
    fn to_intent(
        &self,
        signal: &StrategySignal,
        size: &sizing::SizeDecision,
    ) -> StrategyResult<types::TradeIntent>;
}

/// `Engine::tick` -> a batch of real, sized `TradeIntent`s, with the
/// kill switch and the fee/confidence gates already applied.
/// Implemented by [`engine::DefaultEngine`].
pub trait StrategyEngine: Send + Sync {
    fn tick(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<types::TradeIntent>>;
}
