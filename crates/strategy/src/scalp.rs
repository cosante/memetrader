//! Fee-aware scalping strategy. **Never emits a signal whose own
//! estimated edge would not survive the engine's round-trip fee
//! estimate** — this is checked inside `evaluate`, not left to a
//! downstream filter, so a scalp strategy can never accidentally leak
//! a losing-after-fees signal into the engine.

use types::{Explanation, Mint, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

/// One mint this scalper is watching, with its own pre-computed edge
/// estimate in basis points (from whatever upstream feature/model a
/// caller already ran — this strategy does not compute an edge
/// itself, only decides whether fees have already eaten it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScalpCandidate {
    pub mint: Mint,
    pub estimated_edge_bps: i64,
    pub side: Side,
}

pub struct ScalpStrategy {
    pub id: StrategyId,
    pub candidates: Vec<ScalpCandidate>,
}

impl Strategy for ScalpStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "scalp"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let fee_bps = ctx.engine_config.fee_bps_round_trip as i64;
        let mut signals = Vec::new();

        for candidate in &self.candidates {
            let net_edge_bps = candidate.estimated_edge_bps - fee_bps;
            if net_edge_bps <= 0 {
                // Fees already eat this edge; this is the fee-kill
                // gate `tests/fees_kill_scalp.rs` exercises.
                continue;
            }

            let confidence = (net_edge_bps as f64 / 500.0).clamp(0.0, 1.0);
            let explanation = Explanation::new(format!(
                "scalp: estimated edge {}bps minus {}bps round-trip fee leaves {}bps net",
                candidate.estimated_edge_bps, fee_bps, net_edge_bps
            ))
            .with_reason(Reason::weighted(
                "net_edge_bps",
                format!("{net_edge_bps} bps after fees"),
                net_edge_bps as f64,
            ));

            signals.push(StrategySignal::new(
                self.id,
                candidate.mint,
                candidate.side,
                confidence,
                net_edge_bps,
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
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn config(fee_bps: u32) -> EngineConfig {
        EngineConfig {
            min_confidence: 0.0,
            fee_bps_round_trip: fee_bps,
            ..EngineConfig::default()
        }
    }

    #[test]
    fn an_edge_inside_fees_emits_nothing() {
        let strategy = ScalpStrategy {
            id: StrategyId::new(),
            candidates: vec![ScalpCandidate {
                mint: mint(),
                estimated_edge_bps: 50,
                side: Side::Buy,
            }],
        };
        let config = config(100);
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert!(signals.is_empty());
    }

    #[test]
    fn an_edge_outside_fees_emits_a_signal() {
        let strategy = ScalpStrategy {
            id: StrategyId::new(),
            candidates: vec![ScalpCandidate {
                mint: mint(),
                estimated_edge_bps: 300,
                side: Side::Buy,
            }],
        };
        let config = config(100);
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].edge_bps, 200);
    }
}
