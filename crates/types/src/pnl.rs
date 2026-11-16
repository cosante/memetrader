//! P&L accounting primitives. Deliberately itemized: `report` and the
//! dashboard need to show the owner where money actually went (fees, tips,
//! and failed-tx cost are not the same line as fills), and the agent-facing
//! `ToolResult` needs the same breakdown to reason about cost.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{IntentId, StrategyId};
use crate::money::UsdMicros;
use crate::side::Side;

/// One executed fill against an intent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub intent_id: IntentId,
    pub side: Side,
    pub price_usd_micros: UsdMicros,
    pub filled_token_amount: u64,
    pub filled_at: DateTime<Utc>,
    pub signature: Option<String>,
}

/// A fee paid to a venue, program, or router — distinct from a priority tip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeeLine {
    pub label: String,
    pub amount_usd_micros: UsdMicros,
}

/// A priority/jito tip paid to try to land a transaction. Tracked
/// separately from [`FeeLine`] because tips are paid whether or not the
/// transaction lands, and `report`/`promote` need that distinction to score
/// a strategy's real cost of execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TipLine {
    pub amount_usd_micros: UsdMicros,
    pub landed: bool,
}

/// Cost of a transaction that was signed/sent but failed or never landed
/// (e.g. tip paid, no fill, or a base fee burned on a failed instruction).
/// Kept distinct so "my strategy lost money because of failed sends" is
/// visible instead of silently folded into trading P&L.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailedTxCost {
    pub intent_id: IntentId,
    pub reason: String,
    pub cost_usd_micros: UsdMicros,
    pub occurred_at: DateTime<Utc>,
}

/// A point-in-time P&L rollup, scoped to one strategy (or `None` for the
/// whole account) over a window ending at `as_of`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PnlSnapshot {
    pub as_of: DateTime<Utc>,
    pub strategy_id: Option<StrategyId>,
    pub realized_usd_micros: UsdMicros,
    pub unrealized_usd_micros: UsdMicros,
    pub fees_usd_micros: UsdMicros,
    pub tips_usd_micros: UsdMicros,
    pub failed_tx_cost_usd_micros: UsdMicros,
    pub fill_count: u64,
}

impl PnlSnapshot {
    /// Net P&L after every itemized cost. Returns an error (via the
    /// `UsdMicros` checked-add chain, surfaced as a panic-free `Result`
    /// upstream) only on genuine i64 overflow, which should never happen at
    /// SOL-meme-trade notional sizes.
    pub fn net_usd_micros(&self) -> Result<UsdMicros, crate::error::TypesError> {
        (self.realized_usd_micros + self.unrealized_usd_micros)?
            .checked_sub_cost(self.fees_usd_micros)?
            .checked_sub_cost(self.tips_usd_micros)?
            .checked_sub_cost(self.failed_tx_cost_usd_micros)
    }
}

trait CheckedSubCost {
    fn checked_sub_cost(self, cost: UsdMicros) -> Result<UsdMicros, crate::error::TypesError>;
}

impl CheckedSubCost for UsdMicros {
    fn checked_sub_cost(self, cost: UsdMicros) -> Result<UsdMicros, crate::error::TypesError> {
        self - cost
    }
}
