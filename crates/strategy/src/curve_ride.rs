//! pump.fun curve ride / fade with graduation awareness: rides a
//! curve while `complete` is `false` and progress is still climbing,
//! fades (sells) once the curve has already graduated (`complete ==
//! true`) and there is nothing left to ride.

use types::{Explanation, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct CurveRideStrategy {
    pub id: StrategyId,
    /// Minimum curve progress (tokens sold / total supply) before this
    /// strategy considers riding — too early is mostly noise.
    pub min_progress: f64,
}

impl Strategy for CurveRideStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "curve_ride"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let mut signals = Vec::new();

        for mint in ctx.candidate_mints {
            let Some(curve) = ctx.curves.get(mint) else {
                continue;
            };
            if curve.token_total_supply == 0 {
                continue;
            }
            let progress = 1.0
                - (curve.real_token_reserves.min(curve.token_total_supply) as f64
                    / curve.token_total_supply as f64);

            if curve.complete {
                // Already graduated: nothing left on this curve to
                // ride — fade out of any remaining spot exposure.
                let explanation = Explanation::new(format!(
                    "curve_ride: {mint} has already graduated, fading the curve position"
                ));
                signals.push(StrategySignal::new(
                    self.id,
                    *mint,
                    Side::Sell,
                    0.5,
                    0,
                    ctx.now,
                    explanation,
                ));
                continue;
            }

            if progress < self.min_progress {
                continue;
            }

            let confidence = progress.clamp(0.0, 1.0);
            let explanation = Explanation::new(format!(
                "curve_ride: {mint} curve is {:.1}% sold, still open (not graduated)",
                progress * 100.0
            ))
            .with_reason(Reason::weighted(
                "progress",
                format!("{progress:.4}"),
                progress,
            ));

            signals.push(StrategySignal::new(
                self.id,
                *mint,
                Side::Buy,
                confidence,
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
    use decode::PumpCurve;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, TokenProgramKind};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn curve(real_token_reserves: u64, complete: bool) -> PumpCurve {
        PumpCurve {
            virtual_token_reserves: 0,
            virtual_sol_reserves: 0,
            real_token_reserves,
            real_sol_reserves: 0,
            token_total_supply: 1_000_000,
            complete,
        }
    }

    #[test]
    fn a_graduated_curve_emits_a_sell() {
        let m = mint();
        let strategy = CurveRideStrategy {
            id: StrategyId::new(),
            min_progress: 0.3,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture.curves.insert(m, curve(0, true));
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Sell);
    }

    #[test]
    fn an_early_curve_below_min_progress_emits_nothing() {
        let m = mint();
        let strategy = CurveRideStrategy {
            id: StrategyId::new(),
            min_progress: 0.3,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture.curves.insert(m, curve(950_000, false));
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }

    #[test]
    fn a_mid_curve_in_progress_emits_a_buy() {
        let m = mint();
        let strategy = CurveRideStrategy {
            id: StrategyId::new(),
            min_progress: 0.3,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.candidate_mints.push(m);
        fixture.curves.insert(m, curve(400_000, false));
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Buy);
    }
}
