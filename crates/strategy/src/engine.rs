//! Main loop: every registered strategy's signals, filtered by
//! confidence, sized by `sizing`, turned into intents by
//! [`SignalToIntent`], and finally passed through the kill hook. This
//! is the one place in this crate that actually produces
//! `types::TradeIntent`s — no strategy module does that itself.

use types::{AgentId, Mode, ScoredSignal, TradeIntent, Venue};

use crate::error::StrategyResult;
use crate::kill_hook::filter_for_kill;
use crate::{EngineConfig, SignalToIntent, StrategyContext, StrategyEngine, StrategySignal};

/// The default [`SignalToIntent`]: builds a spot [`TradeIntent`] on
/// `types::Venue::Pump` (today's only wired-up launch/trade venue, per
/// `DECISIONS.md` item 2) at `ctx`'s configured slippage, in
/// [`types::Mode::Paper`] — this engine never upgrades a signal to
/// `Mode::Live` on its own; that is an owner/policy decision made
/// entirely outside this crate.
pub struct DefaultSignalToIntent {
    pub max_slippage_bps: u32,
}

impl SignalToIntent for DefaultSignalToIntent {
    fn to_intent(
        &self,
        signal: &StrategySignal,
        size: &sizing::SizeDecision,
    ) -> StrategyResult<TradeIntent> {
        Ok(TradeIntent {
            id: types::IntentId::new(),
            agent: AgentId::ClaudeCode,
            mode: Mode::Paper,
            venue: Venue::Pump,
            mint: signal.mint,
            side: signal.side,
            amount_lamports: size.capped_lamports,
            max_slippage_bps: self.max_slippage_bps,
            reason: signal.explanation.clone(),
        })
    }
}

/// A minimal `types::ScoredSignal` wrapper so this crate's own
/// `StrategySignal` can reach `sizing::Sizer::size`, which only ever
/// reads `signal.mint` from it (see `sizing::fixed`/`sizing::kelly`'s
/// own `Sizer` impls) — the `alpha_id` here is a fresh, disposable id,
/// never a real published candidate's.
fn to_scored_signal(signal: &StrategySignal) -> ScoredSignal {
    ScoredSignal {
        alpha_id: types::AlphaId::new(),
        mint: signal.mint,
        score: signal.confidence,
        scored_at: signal.emitted_at,
        reason: signal.explanation.clone(),
    }
}

pub struct DefaultEngine {
    pub registry: crate::StrategyRegistry,
    pub sizer: Box<dyn sizing::Sizer>,
    pub signal_to_intent: Box<dyn SignalToIntent>,
}

impl DefaultEngine {
    pub fn new(
        registry: crate::StrategyRegistry,
        sizer: Box<dyn sizing::Sizer>,
        max_slippage_bps: u32,
    ) -> Self {
        Self {
            registry,
            sizer,
            signal_to_intent: Box::new(DefaultSignalToIntent { max_slippage_bps }),
        }
    }
}

impl StrategyEngine for DefaultEngine {
    fn tick(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<TradeIntent>> {
        let config: &EngineConfig = ctx.engine_config;
        let sizing_policy = sizing::SizingPolicy {
            caps: config.caps,
            sol_usd_price_usd_micros: config.sol_usd_price_usd_micros,
        };
        let book = sizing::Book::new(ctx.portfolio, ctx.positions);

        let mut intents = Vec::new();
        for strategy in self.registry.strategies() {
            for signal in strategy.evaluate(ctx)? {
                if signal.confidence < config.min_confidence {
                    continue;
                }

                let scored = to_scored_signal(&signal);
                let size = self.sizer.size(&scored, &book, &sizing_policy)?;
                if size.capped_lamports.0 == 0 {
                    // Sized to nothing (caps, correlation guard, or a
                    // flat book) — never worth an intent at all.
                    continue;
                }

                intents.push(self.signal_to_intent.to_intent(&signal, &size)?);
            }
        }

        tracing::info!(
            count = intents.len(),
            "strategy: engine tick produced intents"
        );

        Ok(filter_for_kill(intents, ctx.kill_tripped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scalp::{ScalpCandidate, ScalpStrategy};
    use crate::StrategyRegistry;
    use sizing::{CompoundingState, FixedSizer, Fraction};
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, Side, StrategyId, TokenProgramKind, UsdMicros};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn engine_with_scalp(edge_bps: i64, fee_bps: u32) -> (DefaultEngine, Mint) {
        let m = mint();
        let strategy = std::sync::Arc::new(ScalpStrategy {
            id: StrategyId::new(),
            candidates: vec![ScalpCandidate {
                mint: m,
                estimated_edge_bps: edge_bps,
                side: Side::Buy,
            }],
        });
        let registry = StrategyRegistry::new().register(strategy);
        let sizer = Box::new(FixedSizer::fraction_of_equity(
            Fraction::new(0.05).unwrap(),
            CompoundingState::disabled(UsdMicros::ZERO),
        ));
        let engine = DefaultEngine::new(registry, sizer, 50);
        let _ = fee_bps;
        (engine, m)
    }

    #[test]
    fn a_profitable_scalp_produces_an_explained_intent() {
        let (engine, _m) = engine_with_scalp(500, 100);
        let config = EngineConfig {
            min_confidence: 0.0,
            fee_bps_round_trip: 100,
            ..EngineConfig::default()
        };
        let fixture = crate::test_support::Fixture::new();
        let ctx = fixture.context(&config);
        let intents = engine.tick(&ctx).unwrap();
        assert_eq!(intents.len(), 1);
        assert!(!intents[0].reason.summary.is_empty());
    }

    #[test]
    fn a_tripped_kill_switch_produces_no_intents_even_with_a_good_edge() {
        let (engine, _m) = engine_with_scalp(500, 100);
        let config = EngineConfig {
            min_confidence: 0.0,
            fee_bps_round_trip: 100,
            ..EngineConfig::default()
        };
        let fixture = crate::test_support::Fixture::new().with_kill_tripped(true);
        let ctx = fixture.context(&config);
        let intents = engine.tick(&ctx).unwrap();
        assert!(intents.is_empty());
    }
}
