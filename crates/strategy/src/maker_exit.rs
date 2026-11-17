//! Exit-only strategy driven by positions' own TP/SL/trailing/max-hold
//! logic. Never opens anything — it only turns
//! `positions::PositionManager::evaluate_exits` recommendations into
//! [`StrategySignal`]s on the closing side of whatever is open.

use types::{Explanation, Reason, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct MakerExitStrategy {
    pub id: StrategyId,
}

impl Strategy for MakerExitStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "maker_exit"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        use std::collections::HashMap;
        use types::PositionId;

        let open: HashMap<PositionId, positions::ManagedPosition> = ctx
            .positions
            .open_positions()
            .into_iter()
            .map(|p| (p.position.id, p))
            .collect();

        let exits = ctx.positions.evaluate_exits(ctx.now)?;
        let mut signals = Vec::new();

        for exit in exits {
            let Some(managed) = open.get(&exit.position_id) else {
                continue;
            };
            let Some(mint) = managed.position.mint else {
                // Perp exits (symbol-keyed) are not this strategy's
                // concern — it only mirrors spot positions.
                continue;
            };

            let close_side = managed.position.side.opposite();
            let explanation = Explanation::new(format!(
                "maker_exit: closing {mint} on {:?} ({})",
                close_side,
                exit.reason.as_str()
            ))
            .with_reason(Reason::new("exit_reason", exit.reason.as_str()));

            signals.push(StrategySignal::new(
                self.id,
                mint,
                close_side,
                1.0,
                0,
                ctx.now,
                explanation,
            ));
        }

        Ok(signals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EngineConfig;

    #[test]
    fn no_open_positions_emits_nothing() {
        let strategy = MakerExitStrategy {
            id: StrategyId::new(),
        };
        let config = EngineConfig::default();
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }
}
