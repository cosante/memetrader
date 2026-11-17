//! Automatic rollback when a promoted strategy breaches a gate after the
//! fact (e.g. live drawdown exceeds the configured ceiling). Rollback
//! always restores the slot's last champion — never leaves the slot
//! empty by accident and never picks a "next best" candidate on its own;
//! that is a fresh `Promoter::consider` call, made deliberately, not an
//! automatic side effect of a rollback.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::champion::{ChampionRecord, Slot};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rollback {
    pub slot: Slot,
    pub rolled_back_from: types::StrategyId,
    pub rolled_back_to: Option<types::StrategyId>,
    pub reason: String,
    pub at: DateTime<Utc>,
}

/// A breach is strictly "drawdown grew past the ceiling", mirroring
/// [`crate::gates::PromotionGate::max_drawdown`]'s own `>=` check so the
/// two can never silently disagree about where the line is.
pub fn drawdown_breached(observed_drawdown: f64, max_drawdown: f64) -> bool {
    observed_drawdown >= max_drawdown
}

pub fn build(
    slot: Slot,
    demoted: &ChampionRecord,
    restored: Option<&ChampionRecord>,
    reason: impl Into<String>,
) -> Rollback {
    Rollback {
        slot,
        rolled_back_from: demoted.strategy_id,
        rolled_back_to: restored.map(|r| r.strategy_id),
        reason: reason.into(),
        at: Utc::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawdown_at_or_above_the_ceiling_breaches() {
        assert!(drawdown_breached(0.25, 0.25));
        assert!(drawdown_breached(0.30, 0.25));
        assert!(!drawdown_breached(0.10, 0.25));
    }
}
