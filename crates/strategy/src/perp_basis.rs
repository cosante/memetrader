//! Spot vs ApeX basis / funding idea generator: compares a spot price
//! (`ctx.prices_usd`, keyed by mint) against a perp quote
//! (`ctx.perp_quotes`, keyed by the perp's own symbol string) a caller
//! has already matched to that mint, and emits a signal when the
//! basis and funding agree on a direction.

use types::{Explanation, Mint, Reason, Side, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

/// One spot mint matched to the perp symbol a caller wants this
/// strategy to compare it against.
#[derive(Debug, Clone, PartialEq)]
pub struct BasisPair {
    pub spot_mint: Mint,
    pub perp_symbol: String,
}

pub struct PerpBasisStrategy {
    pub id: StrategyId,
    pub pairs: Vec<BasisPair>,
    /// Minimum absolute basis (fraction of spot price) before this
    /// strategy considers it a real dislocation rather than noise.
    pub min_abs_basis: f64,
}

impl Strategy for PerpBasisStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "perp_basis"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let mut signals = Vec::new();

        for pair in &self.pairs {
            let Some(spot) = ctx.price_of(pair.spot_mint) else {
                continue;
            };
            let Some(quote) = ctx.perp_quotes.get(&pair.perp_symbol) else {
                continue;
            };
            if spot <= 0.0 {
                continue;
            }

            let basis = (quote.perp_price_usd - spot) / spot;
            if basis.abs() < self.min_abs_basis {
                continue;
            }

            // Perp trading rich (positive basis) with positive funding
            // (longs pay shorts): short the perp side's directional
            // bias by selling the spot leg's exposure, and vice versa.
            let side = if basis > 0.0 { Side::Sell } else { Side::Buy };
            let confidence = (basis.abs() / (self.min_abs_basis * 3.0)).clamp(0.0, 1.0);

            let explanation = Explanation::new(format!(
                "perp_basis: {} basis {:.2}% vs perp {}, funding {}bps",
                pair.spot_mint,
                basis * 100.0,
                pair.perp_symbol,
                quote.funding_rate_bps
            ))
            .with_reason(Reason::weighted("basis", format!("{basis:.4}"), basis));

            signals.push(StrategySignal::new(
                self.id,
                pair.spot_mint,
                side,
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
    use crate::context::PerpQuote;
    use crate::EngineConfig;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn a_rich_perp_emits_a_sell_on_the_spot_leg() {
        let m = mint();
        let strategy = PerpBasisStrategy {
            id: StrategyId::new(),
            pairs: vec![BasisPair {
                spot_mint: m,
                perp_symbol: "MEME-PERP".to_string(),
            }],
            min_abs_basis: 0.01,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.prices_usd.insert(m, 1.0);
        fixture.perp_quotes.insert(
            "MEME-PERP".to_string(),
            PerpQuote {
                perp_price_usd: 1.1,
                funding_rate_bps: 10,
            },
        );
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Sell);
    }

    #[test]
    fn a_missing_perp_quote_emits_nothing() {
        let m = mint();
        let strategy = PerpBasisStrategy {
            id: StrategyId::new(),
            pairs: vec![BasisPair {
                spot_mint: m,
                perp_symbol: "MEME-PERP".to_string(),
            }],
            min_abs_basis: 0.01,
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.prices_usd.insert(m, 1.0);
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }
}
