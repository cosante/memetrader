//! [`StrategySignal`]: one strategy's output for one mint, with an
//! explanation and a confidence — never an instruction, never a key.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{Explainable, Explanation, Mint, Side, StrategyId};

/// `confidence` is in `[0.0, 1.0]`; `edge_bps` is this strategy's own
/// estimate of the round-trip edge in basis points, used by callers
/// (and by `scalp`/`snipe` themselves) to decide whether a fee floor
/// has already eaten the opportunity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategySignal {
    pub strategy_id: StrategyId,
    pub mint: Mint,
    pub side: Side,
    pub confidence: f64,
    pub edge_bps: i64,
    pub emitted_at: DateTime<Utc>,
    pub explanation: Explanation,
}

impl Explainable for StrategySignal {
    fn explain(&self) -> Explanation {
        self.explanation.clone()
    }
}

impl StrategySignal {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        strategy_id: StrategyId,
        mint: Mint,
        side: Side,
        confidence: f64,
        edge_bps: i64,
        emitted_at: DateTime<Utc>,
        explanation: Explanation,
    ) -> Self {
        Self {
            strategy_id,
            mint,
            side,
            confidence: confidence.clamp(0.0, 1.0),
            edge_bps,
            emitted_at,
            explanation,
        }
    }
}
