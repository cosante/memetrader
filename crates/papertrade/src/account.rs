//! A single paper-trading account: cash, at most one open spot position
//! per mint at a time, and the full itemized history (fills, fees, tips,
//! failed-tx costs) needed to compute a real [`types::PnlSnapshot`].
//! Reuses the real `types` money/P&L/position shapes so a paper run's
//! output is structurally identical to what a live run would eventually
//! produce — nothing here is a parallel, incompatible accounting model.

use std::str::FromStr;

use chrono::{DateTime, Utc};
use rand::Rng;
use solana_pubkey::Pubkey;

use types::{
    FailedTxCost, FeeLine, Fill, Mint, PnlSnapshot, Position, PositionId, Side, StrategyId,
    TokenProgramKind, UsdMicros, Venue,
};

use crate::costs::{CostModel, FillOutcome};
use crate::error::{PaperError, PaperResult};
use crate::feed::MarketTick;
use crate::strategy::AccountView;

/// One paper account's open position in a single mint. `avg_entry_price_usd`
/// is kept as `f64` internally (the engine works in plain USD throughout,
/// per `costs.rs`) and converted to [`UsdMicros`] only when a
/// [`types::Position`] snapshot is produced for storage/reporting.
#[derive(Debug, Clone, PartialEq)]
struct OpenPosition {
    id: PositionId,
    mint: String,
    pubkey: Pubkey,
    token_amount: u64,
    avg_entry_price_usd: f64,
    opened_at: DateTime<Utc>,
}

/// A fee-and-fill-aware paper trading ledger for one strategy run.
#[derive(Debug, Clone)]
pub struct PaperAccount {
    pub strategy_id: StrategyId,
    pub venue: Venue,
    starting_cash_usd_micros: UsdMicros,
    cash_usd_micros: UsdMicros,
    position: Option<OpenPosition>,
    pub fills: Vec<Fill>,
    pub fee_lines: Vec<FeeLine>,
    pub tip_lines: Vec<types::TipLine>,
    pub failed_tx_costs: Vec<FailedTxCost>,
    pub realized_usd_micros: UsdMicros,
    /// Net equity (cash + mark-to-market position value) sampled after
    /// every processed tick, in plain USD. `evalkit`'s metrics module
    /// reads this to compute max drawdown and a Sharpe-like ratio.
    pub equity_curve: Vec<(DateTime<Utc>, f64)>,
    /// Realized P&L of each individual sell (after fee/tip), in the order
    /// it happened. `evalkit`'s metrics module reads this to compute a
    /// per-trade win rate — a strategy with positive net P&L but mostly
    /// losing trades looks very different from one with a high win rate,
    /// and the aggregate `realized_usd_micros` alone cannot tell them
    /// apart.
    pub realized_trades_usd_micros: Vec<UsdMicros>,
}

impl PaperAccount {
    pub fn new(strategy_id: StrategyId, venue: Venue, starting_cash: UsdMicros) -> Self {
        Self {
            strategy_id,
            venue,
            starting_cash_usd_micros: starting_cash,
            cash_usd_micros: starting_cash,
            position: None,
            fills: Vec::new(),
            fee_lines: Vec::new(),
            tip_lines: Vec::new(),
            failed_tx_costs: Vec::new(),
            realized_usd_micros: UsdMicros::ZERO,
            equity_curve: Vec::new(),
            realized_trades_usd_micros: Vec::new(),
        }
    }

    pub fn cash_usd_micros(&self) -> UsdMicros {
        self.cash_usd_micros
    }

    pub fn starting_cash_usd_micros(&self) -> UsdMicros {
        self.starting_cash_usd_micros
    }

    pub fn open_position_token_amount(&self) -> u64 {
        self.position.as_ref().map(|p| p.token_amount).unwrap_or(0)
    }

    pub fn open_position_avg_entry_usd(&self) -> f64 {
        self.position
            .as_ref()
            .map(|p| p.avg_entry_price_usd)
            .unwrap_or(0.0)
    }

    /// Net equity (cash + mark-to-market of any open position) at `price_usd`.
    pub fn equity_usd(&self, price_usd: f64) -> f64 {
        let cash = self.cash_usd_micros.as_usd();
        let position_value = self
            .position
            .as_ref()
            .map(|p| p.token_amount as f64 * price_usd)
            .unwrap_or(0.0);
        cash + position_value
    }

    pub fn view(&self, tick: &MarketTick) -> AccountView {
        AccountView {
            cash_usd_micros: self.cash_usd_micros,
            position_token_amount: self.open_position_token_amount(),
            position_avg_entry_usd: self.open_position_avg_entry_usd(),
            last_price_usd: tick.price_usd,
            as_of: tick.observed_at,
        }
    }

    /// Spends `fraction_of_cash` (clamped to `[0, 1]`) of current cash
    /// buying the tick's mint, running it through the cost model. A
    /// failed simulated send still burns the tip and is recorded, but
    /// moves no cash into a position.
    pub fn buy(
        &mut self,
        tick: &MarketTick,
        fraction_of_cash: f64,
        cost_model: &CostModel,
        rng: &mut impl Rng,
    ) -> PaperResult<()> {
        let fraction = fraction_of_cash.clamp(0.0, 1.0);
        let notional_usd = self.cash_usd_micros.as_usd() * fraction;
        if notional_usd <= 0.0 {
            return Ok(());
        }
        let notional_micros = UsdMicros::from_usd(notional_usd)?;
        if notional_micros.0 > self.cash_usd_micros.0 {
            return Err(PaperError::InsufficientCash {
                have: self.cash_usd_micros.0,
                need: notional_micros.0,
            });
        }

        let outcome = cost_model.simulate_fill(rng, tick.price_usd, notional_usd, None);
        match outcome {
            FillOutcome::Failed { tip_burned } => {
                self.cash_usd_micros = self.cash_usd_micros.checked_sub_saturating(tip_burned);
                // MEME-1: a failed send's burned tip is recorded exactly
                // once, via `failed_tx_costs` below — not also as a
                // `TipLine(landed: false)`. `pnl_snapshot`'s `tips_total`
                // sums every `tip_lines` entry regardless of `landed`, so
                // pushing both here meant `net_usd_micros` subtracted the
                // same burned tip twice (see `types::PnlSnapshot::
                // net_usd_micros` and `crates/cli/src/cmds/paper/live.rs`'s
                // `sync_shared_book`, which mirrored the same double
                // subtraction on purpose to stay in sync — now correct
                // without touching either formula).
                self.failed_tx_costs.push(FailedTxCost {
                    intent_id: types::IntentId::new(),
                    reason: "simulated failed send".into(),
                    cost_usd_micros: tip_burned,
                    occurred_at: tick.observed_at,
                });
                Ok(())
            }
            FillOutcome::Landed {
                effective_price_usd,
                fee_usd_micros,
                tip_paid,
                ..
            } => {
                let token_amount = (notional_usd / effective_price_usd).floor().max(0.0) as u64;
                if token_amount == 0 {
                    return Ok(());
                }
                let total_cost = notional_micros
                    .checked_add(fee_usd_micros)?
                    .checked_add(tip_paid)?;
                self.cash_usd_micros = self.cash_usd_micros.checked_sub_saturating(total_cost);
                self.fee_lines.push(FeeLine {
                    label: format!("{}_trading_fee", self.venue.as_str()),
                    amount_usd_micros: fee_usd_micros,
                });
                self.tip_lines.push(types::TipLine {
                    amount_usd_micros: tip_paid,
                    landed: true,
                });

                let pubkey = mint_pubkey(&tick.mint)?;
                let intent_id = types::IntentId::new();
                self.fills.push(Fill {
                    intent_id,
                    side: Side::Buy,
                    price_usd_micros: UsdMicros::from_usd(effective_price_usd)?,
                    filled_token_amount: token_amount,
                    filled_at: tick.observed_at,
                    signature: None,
                });

                let position = self.position.get_or_insert_with(|| OpenPosition {
                    id: PositionId::new(),
                    mint: tick.mint.clone(),
                    pubkey,
                    token_amount: 0,
                    avg_entry_price_usd: effective_price_usd,
                    opened_at: tick.observed_at,
                });
                let new_avg = types::average_in(
                    position.token_amount,
                    UsdMicros::from_usd(position.avg_entry_price_usd)?,
                    token_amount,
                    UsdMicros::from_usd(effective_price_usd)?,
                )?;
                position.token_amount += token_amount;
                position.avg_entry_price_usd = new_avg.as_usd();
                Ok(())
            }
        }
    }

    /// Sells `fraction_of_position` (clamped to `[0, 1]`) of the current
    /// open position at the tick's price, through the cost model.
    pub fn sell(
        &mut self,
        tick: &MarketTick,
        fraction_of_position: f64,
        cost_model: &CostModel,
        rng: &mut impl Rng,
    ) -> PaperResult<()> {
        let fraction = fraction_of_position.clamp(0.0, 1.0);
        let Some(position) = self.position.as_mut() else {
            return Err(PaperError::NoPosition(tick.mint.clone()));
        };
        let sell_amount = ((position.token_amount as f64) * fraction).floor() as u64;
        if sell_amount == 0 {
            return Ok(());
        }
        let notional_usd = sell_amount as f64 * tick.price_usd;
        let entry_price_usd = position.avg_entry_price_usd;

        let outcome = cost_model.simulate_fill(rng, tick.price_usd, notional_usd, None);
        match outcome {
            FillOutcome::Failed { tip_burned } => {
                self.cash_usd_micros = self.cash_usd_micros.checked_sub_saturating(tip_burned);
                // MEME-1: a failed send's burned tip is recorded exactly
                // once, via `failed_tx_costs` below — not also as a
                // `TipLine(landed: false)`. `pnl_snapshot`'s `tips_total`
                // sums every `tip_lines` entry regardless of `landed`, so
                // pushing both here meant `net_usd_micros` subtracted the
                // same burned tip twice (see `types::PnlSnapshot::
                // net_usd_micros` and `crates/cli/src/cmds/paper/live.rs`'s
                // `sync_shared_book`, which mirrored the same double
                // subtraction on purpose to stay in sync — now correct
                // without touching either formula).
                self.failed_tx_costs.push(FailedTxCost {
                    intent_id: types::IntentId::new(),
                    reason: "simulated failed send".into(),
                    cost_usd_micros: tip_burned,
                    occurred_at: tick.observed_at,
                });
                Ok(())
            }
            FillOutcome::Landed {
                effective_price_usd,
                fee_usd_micros,
                tip_paid,
                ..
            } => {
                let proceeds_usd = sell_amount as f64 * effective_price_usd;
                let proceeds_micros = UsdMicros::from_usd(proceeds_usd)?;
                let net_proceeds = proceeds_micros
                    .checked_sub_saturating(fee_usd_micros)
                    .checked_sub_saturating(tip_paid);
                self.cash_usd_micros = self.cash_usd_micros.checked_add(net_proceeds)?;

                let realized_per_token = effective_price_usd - entry_price_usd;
                let realized_usd = realized_per_token * sell_amount as f64;
                let realized_micros = UsdMicros::from_usd(realized_usd)?;
                self.realized_usd_micros = self
                    .realized_usd_micros
                    .checked_add_saturating(realized_micros);
                // Net of this sell's own fee+tip (not of the matching
                // buy's fee+tip, which was already spent out of cash
                // separately) — close enough for a per-trade win/loss
                // count without double-booking the entry-side cost here.
                let net_this_trade = realized_micros
                    .checked_sub_saturating(fee_usd_micros)
                    .checked_sub_saturating(tip_paid);
                self.realized_trades_usd_micros.push(net_this_trade);

                self.fee_lines.push(FeeLine {
                    label: format!("{}_trading_fee", self.venue.as_str()),
                    amount_usd_micros: fee_usd_micros,
                });
                self.tip_lines.push(types::TipLine {
                    amount_usd_micros: tip_paid,
                    landed: true,
                });
                self.fills.push(Fill {
                    intent_id: types::IntentId::new(),
                    side: Side::Sell,
                    price_usd_micros: UsdMicros::from_usd(effective_price_usd)?,
                    filled_token_amount: sell_amount,
                    filled_at: tick.observed_at,
                    signature: None,
                });

                position.token_amount -= sell_amount;
                if position.token_amount == 0 {
                    self.position = None;
                }
                Ok(())
            }
        }
    }

    pub fn record_equity(&mut self, as_of: DateTime<Utc>, price_usd: f64) {
        self.equity_curve.push((as_of, self.equity_usd(price_usd)));
    }

    /// Current open position as a [`types::Position`] snapshot, if any —
    /// for persisting through `storage::Store::put_position_snapshot`.
    pub fn position_snapshot(&self) -> PaperResult<Option<Position>> {
        let Some(p) = &self.position else {
            return Ok(None);
        };
        Ok(Some(Position {
            id: p.id,
            venue: self.venue,
            mint: Some(Mint::new(p.pubkey, TokenProgramKind::Legacy)),
            symbol: None,
            side: Side::Buy,
            size_token_amount: p.token_amount,
            avg_entry_price_usd_micros: UsdMicros::from_usd(p.avg_entry_price_usd)?,
            opened_at: p.opened_at,
            closed_at: None,
        }))
    }

    /// Itemized P&L snapshot as of `as_of`, marking any open position at
    /// `last_price_usd`.
    pub fn pnl_snapshot(
        &self,
        as_of: DateTime<Utc>,
        last_price_usd: f64,
    ) -> PaperResult<PnlSnapshot> {
        let unrealized_usd = self
            .position
            .as_ref()
            .map(|p| (last_price_usd - p.avg_entry_price_usd) * p.token_amount as f64)
            .unwrap_or(0.0);
        let fees_total = self.fee_lines.iter().try_fold(UsdMicros::ZERO, |acc, f| {
            acc.checked_add(f.amount_usd_micros)
        })?;
        let tips_total = self.tip_lines.iter().fold(UsdMicros::ZERO, |acc, t| {
            acc.checked_add_saturating(t.amount_usd_micros)
        });
        let failed_total = self.failed_tx_costs.iter().fold(UsdMicros::ZERO, |acc, c| {
            acc.checked_add_saturating(c.cost_usd_micros)
        });
        Ok(PnlSnapshot {
            as_of,
            strategy_id: Some(self.strategy_id),
            realized_usd_micros: self.realized_usd_micros,
            unrealized_usd_micros: UsdMicros::from_usd(unrealized_usd)?,
            fees_usd_micros: fees_total,
            tips_usd_micros: tips_total,
            failed_tx_cost_usd_micros: failed_total,
            fill_count: self.fills.len() as u64,
        })
    }
}

fn mint_pubkey(mint: &str) -> PaperResult<Pubkey> {
    Pubkey::from_str(mint).map_err(|e| PaperError::InvalidMint(mint.to_string(), e.to_string()))
}

/// Small saturating-arithmetic helpers so a simulated run never panics or
/// hard-errors on an edge case that a real `UsdMicros::checked_*` would
/// correctly reject (e.g. cash dipping to exactly zero after fees) — a
/// paper run should keep going and show the strategy as unprofitable,
/// not crash the evaluation.
trait SaturatingMoney {
    fn checked_sub_saturating(self, rhs: UsdMicros) -> UsdMicros;
    fn checked_add_saturating(self, rhs: UsdMicros) -> UsdMicros;
}

impl SaturatingMoney for UsdMicros {
    fn checked_sub_saturating(self, rhs: UsdMicros) -> UsdMicros {
        UsdMicros(self.0.saturating_sub(rhs.0))
    }

    fn checked_add_saturating(self, rhs: UsdMicros) -> UsdMicros {
        UsdMicros(self.0.saturating_add(rhs.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::mock::StepRng;

    fn always_lands() -> StepRng {
        StepRng::new(0, 0)
    }

    fn zero_cost_model() -> CostModel {
        CostModel {
            fee_bps: 0,
            base_slippage_bps: 0,
            impact_bps_per_pct_of_liquidity: 0,
            reference_liquidity_usd: 1_000_000.0,
            tip_usd_micros: 0,
            failed_tx_rate: 0.0,
        }
    }

    fn tick(mint: &str, price_usd: f64) -> MarketTick {
        MarketTick {
            mint: mint.to_string(),
            price_usd,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn buy_then_sell_at_same_price_with_zero_cost_is_flat() {
        let mint = Pubkey::new_unique().to_string();
        let mut account = PaperAccount::new(
            StrategyId::new(),
            Venue::Jupiter,
            UsdMicros::from_usd(1_000.0).unwrap(),
        );
        let model = zero_cost_model();
        let mut rng = always_lands();

        account
            .buy(&tick(&mint, 1.0), 0.5, &model, &mut rng)
            .unwrap();
        assert_eq!(account.open_position_token_amount(), 500);

        account
            .sell(&tick(&mint, 1.0), 1.0, &model, &mut rng)
            .unwrap();
        assert_eq!(account.open_position_token_amount(), 0);
        assert_eq!(
            account.cash_usd_micros(),
            UsdMicros::from_usd(1_000.0).unwrap()
        );
        assert_eq!(account.realized_usd_micros, UsdMicros::ZERO);
    }

    #[test]
    fn fees_make_a_round_trip_at_flat_price_a_loss() {
        let mint = Pubkey::new_unique().to_string();
        let mut account = PaperAccount::new(
            StrategyId::new(),
            Venue::Pump,
            UsdMicros::from_usd(1_000.0).unwrap(),
        );
        let model = CostModel::conservative_default();
        // Force every attempt to land so we isolate the fee/slippage
        // effect from the failed-tx branch.
        let model = CostModel {
            failed_tx_rate: 0.0,
            ..model
        };
        let mut rng = always_lands();

        account
            .buy(&tick(&mint, 1.0), 1.0, &model, &mut rng)
            .unwrap();
        let bought = account.open_position_token_amount();
        assert!(bought > 0);
        account
            .sell(&tick(&mint, 1.0), 1.0, &model, &mut rng)
            .unwrap();

        assert!(
            account.cash_usd_micros().0 < UsdMicros::from_usd(1_000.0).unwrap().0,
            "round trip at flat price should lose money to fees+slippage+tips"
        );
    }

    #[test]
    fn selling_with_no_open_position_errors() {
        let mut account = PaperAccount::new(
            StrategyId::new(),
            Venue::Jupiter,
            UsdMicros::from_usd(100.0).unwrap(),
        );
        let model = zero_cost_model();
        let mut rng = always_lands();
        let mint = Pubkey::new_unique().to_string();
        let err = account
            .sell(&tick(&mint, 1.0), 1.0, &model, &mut rng)
            .unwrap_err();
        assert!(matches!(err, PaperError::NoPosition(_)));
    }

    #[test]
    fn buy_fraction_is_clamped_to_available_cash() {
        let mint = Pubkey::new_unique().to_string();
        let mut account = PaperAccount::new(
            StrategyId::new(),
            Venue::Jupiter,
            UsdMicros::from_usd(100.0).unwrap(),
        );
        let model = zero_cost_model();
        let mut rng = always_lands();
        // fraction_of_cash > 1.0 must not overspend.
        account
            .buy(&tick(&mint, 1.0), 5.0, &model, &mut rng)
            .unwrap();
        assert_eq!(account.cash_usd_micros(), UsdMicros::ZERO);
    }

    /// MEME-1 regression guard: a single failed send's burned tip must
    /// leave net P&L exactly once, not twice. Before the fix, the
    /// `Failed` branch pushed the same `tip_burned` amount into both
    /// `tip_lines` (summed into `tips_usd_micros`) and `failed_tx_costs`
    /// (summed into `failed_tx_cost_usd_micros`), so
    /// `PnlSnapshot::net_usd_micros` subtracted it twice (net P&L of
    /// -$0.04 instead of the real -$0.02 for a $0.02 tip). After the
    /// fix, `tip_lines` only ever contains landed tips, so the burned
    /// tip is counted exactly once via `failed_tx_cost_usd_micros`.
    #[test]
    fn failed_send_tip_is_subtracted_from_net_pnl_exactly_once() {
        let mint = Pubkey::new_unique().to_string();
        let starting_cash = UsdMicros::from_usd(1_000.0).unwrap();
        let mut account = PaperAccount::new(StrategyId::new(), Venue::Pump, starting_cash);
        let tip_usd_micros: i64 = 20_000; // $0.02, same as CostModel::conservative_default's tip.
        let model = CostModel {
            fee_bps: 0,
            base_slippage_bps: 0,
            impact_bps_per_pct_of_liquidity: 0,
            reference_liquidity_usd: 1_000_000.0,
            tip_usd_micros,
            failed_tx_rate: 1.0, // force every attempt to fail.
        };
        let mut rng = always_lands(); // RNG is irrelevant once failed_tx_rate == 1.0.

        account
            .buy(&tick(&mint, 1.0), 0.5, &model, &mut rng)
            .unwrap();

        // Exactly one itemized record of the failed send's cost, not two.
        assert_eq!(
            account.tip_lines.len(),
            0,
            "a failed send must not also push a TipLine"
        );
        assert_eq!(account.failed_tx_costs.len(), 1);
        assert_eq!(
            account.failed_tx_costs[0].cost_usd_micros,
            UsdMicros(tip_usd_micros)
        );

        let snapshot = account.pnl_snapshot(Utc::now(), 1.0).unwrap();
        assert_eq!(snapshot.tips_usd_micros, UsdMicros::ZERO);
        assert_eq!(
            snapshot.failed_tx_cost_usd_micros,
            UsdMicros(tip_usd_micros)
        );

        let net = snapshot.net_usd_micros().unwrap();
        // realized_usd_micros == 0, unrealized == 0 (no fill landed, no
        // position opened), fees == 0: net P&L must be exactly
        // -tip_usd_micros, not -2*tip_usd_micros.
        assert_eq!(net, UsdMicros(-tip_usd_micros));

        // Cash was debited by exactly the tip once (checked_sub_saturating
        // in the Failed branch), matching net P&L for this single attempt.
        assert_eq!(
            account.cash_usd_micros(),
            (starting_cash - UsdMicros(tip_usd_micros)).unwrap()
        );
    }

    #[test]
    fn pnl_snapshot_includes_itemized_costs() {
        let mint = Pubkey::new_unique().to_string();
        let mut account = PaperAccount::new(
            StrategyId::new(),
            Venue::Jupiter,
            UsdMicros::from_usd(1_000.0).unwrap(),
        );
        let model = CostModel {
            failed_tx_rate: 0.0,
            ..CostModel::conservative_default()
        };
        let mut rng = always_lands();
        account
            .buy(&tick(&mint, 1.0), 0.5, &model, &mut rng)
            .unwrap();
        let snap = account.pnl_snapshot(Utc::now(), 1.0).unwrap();
        assert!(snap.fees_usd_micros.0 > 0);
        assert!(snap.tips_usd_micros.0 > 0);
        assert_eq!(snap.fill_count, 1);
    }
}
