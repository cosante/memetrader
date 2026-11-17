//! On-chain copy of allowlisted wallets. Mirrors the side of any trade
//! in `ctx.recent_trades` whose `trader` is in `ctx.copy_allowlist` —
//! size is deliberately **not** decided here; `sizing` applies the
//! owner's own caps to the signal this strategy emits, the same "typed
//! recommendation, not a sized action" boundary every strategy in this
//! crate keeps.

use types::{Explanation, Reason, StrategyId};

use crate::error::StrategyResult;
use crate::{Strategy, StrategyContext, StrategySignal};

pub struct CopyStrategy {
    pub id: StrategyId,
}

impl Strategy for CopyStrategy {
    fn id(&self) -> StrategyId {
        self.id
    }

    fn name(&self) -> &'static str {
        "copy"
    }

    fn evaluate(&self, ctx: &StrategyContext<'_>) -> StrategyResult<Vec<StrategySignal>> {
        let mut signals = Vec::new();

        for trade in ctx.recent_trades {
            let Some(trader) = &trade.trader else {
                continue;
            };
            if !ctx.copy_allowlist.contains(trader) {
                continue;
            }

            let explanation = Explanation::new(format!(
                "copy: allowlisted wallet {trader} traded {:?} on {}",
                trade.side, trade.mint
            ))
            .with_reason(Reason::new("allowlisted_wallet", trader.clone()));

            signals.push(StrategySignal::new(
                self.id,
                trade.mint,
                trade.side,
                0.6,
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
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, Side, TokenProgramKind, Venue};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn trade(mint: Mint, trader: &str) -> ingest::TradeUpdate {
        ingest::TradeUpdate {
            venue: Venue::Pump,
            mint,
            side: Side::Buy,
            signature: "sig".to_string(),
            trader: Some(trader.to_string()),
            sol_lamports: Some(1_000),
            token_amount: None,
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn a_non_allowlisted_trader_is_ignored() {
        let strategy = CopyStrategy {
            id: StrategyId::new(),
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.recent_trades.push(trade(mint(), "stranger"));
        let ctx = fixture.context(&config);
        assert!(strategy.evaluate(&ctx).unwrap().is_empty());
    }

    #[test]
    fn an_allowlisted_trader_is_mirrored() {
        let strategy = CopyStrategy {
            id: StrategyId::new(),
        };
        let config = EngineConfig::default();
        let mut fixture = crate::test_support::Fixture::new();
        fixture.copy_allowlist.insert("kol1".to_string());
        fixture.recent_trades.push(trade(mint(), "kol1"));
        let ctx = fixture.context(&config);
        let signals = strategy.evaluate(&ctx).unwrap();
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].side, Side::Buy);
    }
}
