//! Paper execution: every [`crate::OrderIntent`] is simulated through
//! `papertrade`'s own [`papertrade::PaperAccount`] — the exact
//! fee/slippage/failed-send cost model every other paper run in this
//! workspace (`paper --live`, `evalkit`, `shadow`) already shares,
//! never a second, hand-rolled fill path.
//!
//! **Sizing seam, named not hidden**: [`types::TradeIntent::
//! amount_lamports`] is SOL-denominated; `PaperAccount` is
//! USD-denominated. A buy converts `amount_lamports` to a USD notional
//! using [`crate::ExecutionContext::sol_usd_price`], then spends that
//! fraction of cash (clamped to total cash by `PaperAccount::buy`
//! itself, same as every other caller of that method). A sell always
//! fully exits the open position (`fraction_of_position: 1.0`) —
//! `TradeIntent::amount_lamports`'s "lamports-equivalent floor to
//! accept" semantics for a *partial* sell is not a solved sizing model
//! anywhere in this workspace yet (see that field's own doc comment);
//! guessing one here would be inventing a number this crate has no
//! real basis for.

use std::sync::Mutex;

use async_trait::async_trait;
use rand::rngs::StdRng;
use rand::SeedableRng;

use papertrade::{CostModel, MarketTick, PaperAccount};
use types::{Side, StrategyId, UsdMicros, Venue};

use crate::error::{ExecutorError, ExecutorResult};
use crate::{ExecutionContext, ExecutionReceipt, Executor};

/// What one paper fill actually did, read straight off the account
/// after applying it — enough for a caller to show the owner a real
/// simulated fill without reaching back into `PaperAccount` itself.
#[derive(Debug, Clone, PartialEq)]
pub struct PaperFillReceipt {
    pub side: Side,
    pub cash_usd_after: f64,
    pub open_position_token_amount_after: u64,
}

struct PaperState {
    account: PaperAccount,
    cost_model: CostModel,
    rng: StdRng,
}

pub struct PaperBackend {
    state: Mutex<PaperState>,
}

impl PaperBackend {
    pub fn new(venue: Venue, starting_cash: UsdMicros, cost_model: CostModel) -> Self {
        Self {
            state: Mutex::new(PaperState {
                account: PaperAccount::new(StrategyId::new(), venue, starting_cash),
                cost_model,
                rng: StdRng::from_entropy(),
            }),
        }
    }

    /// Deterministic constructor for tests that need reproducible
    /// fill outcomes — same reasoning as `papertrade::PaperEngine::
    /// with_rng`.
    pub fn with_rng(
        venue: Venue,
        starting_cash: UsdMicros,
        cost_model: CostModel,
        rng: StdRng,
    ) -> Self {
        Self {
            state: Mutex::new(PaperState {
                account: PaperAccount::new(StrategyId::new(), venue, starting_cash),
                cost_model,
                rng,
            }),
        }
    }

    pub fn cash_usd(&self) -> f64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account
            .cash_usd_micros()
            .as_usd()
    }

    pub fn open_position_token_amount(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account
            .open_position_token_amount()
    }
}

#[async_trait]
impl Executor for PaperBackend {
    async fn execute(
        &self,
        trade: &types::TradeIntent,
        ctx: ExecutionContext,
    ) -> ExecutorResult<ExecutionReceipt> {
        let intent = self.build_intent(trade);
        let mut guard = self
            .state
            .lock()
            .map_err(|_| ExecutorError::PaperLockPoisoned)?;
        // A plain `&mut PaperState` (not the `MutexGuard` itself) so
        // the borrow checker can split `state.account`/`state.rng`
        // into disjoint field borrows the same way
        // `papertrade::PaperEngine::process_tick` does on its own
        // `&mut self`.
        let state: &mut PaperState = &mut guard;

        let tick = MarketTick {
            mint: intent.mint.pubkey.to_string(),
            price_usd: ctx.mint_price_usd,
            observed_at: ctx.now,
        };

        match intent.side {
            Side::Buy | Side::Long => {
                let notional_usd = intent.amount_lamports.as_sol() * ctx.sol_usd_price;
                let cash_usd = state.account.cash_usd_micros().as_usd();
                let fraction_of_cash = if cash_usd > 0.0 {
                    (notional_usd / cash_usd).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                state
                    .account
                    .buy(&tick, fraction_of_cash, &state.cost_model, &mut state.rng)?;
            }
            Side::Sell | Side::Short => {
                if state.account.open_position_token_amount() > 0 {
                    state
                        .account
                        .sell(&tick, 1.0, &state.cost_model, &mut state.rng)?;
                }
            }
        }

        Ok(ExecutionReceipt::Paper(PaperFillReceipt {
            side: intent.side,
            cash_usd_after: state.account.cash_usd_micros().as_usd(),
            open_position_token_amount_after: state.account.open_position_token_amount(),
        }))
    }

    fn backend_name(&self) -> &'static str {
        "paper"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_pubkey::Pubkey;
    use types::{
        AgentId, Explanation, IntentId, Lamports, Mint, Mode, TokenProgramKind, TradeIntent,
    };

    fn ctx() -> ExecutionContext {
        ExecutionContext {
            mint_price_usd: 0.01,
            sol_usd_price: 200.0,
            now: Utc::now(),
        }
    }

    fn buy_trade() -> TradeIntent {
        TradeIntent {
            id: IntentId::new(),
            agent: AgentId::ClaudeCode,
            mode: Mode::Paper,
            venue: Venue::Pump,
            mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
            side: Side::Buy,
            amount_lamports: Lamports::from_sol(0.05).unwrap(),
            max_slippage_bps: 150,
            reason: Explanation::new("test buy"),
        }
    }

    #[tokio::test]
    async fn a_buy_spends_cash_and_opens_a_position() {
        let backend = PaperBackend::with_rng(
            Venue::Pump,
            UsdMicros::from_usd(1000.0).unwrap(),
            CostModel {
                failed_tx_rate: 0.0,
                ..CostModel::conservative_default()
            },
            StdRng::seed_from_u64(42),
        );
        let trade = buy_trade();
        let receipt = backend.execute(&trade, ctx()).await.unwrap();
        match receipt {
            ExecutionReceipt::Paper(r) => {
                assert_eq!(r.side, Side::Buy);
                assert!(r.cash_usd_after < 1000.0);
                assert!(r.open_position_token_amount_after > 0);
            }
            ExecutionReceipt::Live(_) => panic!("expected a paper receipt"),
        }
        assert!(backend.open_position_token_amount() > 0);
    }

    #[tokio::test]
    async fn a_sell_with_no_open_position_is_a_no_op_not_an_error() {
        let backend = PaperBackend::with_rng(
            Venue::Pump,
            UsdMicros::from_usd(1000.0).unwrap(),
            CostModel::conservative_default(),
            StdRng::seed_from_u64(1),
        );
        let mut trade = buy_trade();
        trade.side = Side::Sell;
        let receipt = backend.execute(&trade, ctx()).await.unwrap();
        match receipt {
            ExecutionReceipt::Paper(r) => assert_eq!(r.open_position_token_amount_after, 0),
            ExecutionReceipt::Live(_) => panic!("expected a paper receipt"),
        }
    }
}
