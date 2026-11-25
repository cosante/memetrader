//! `positions`: open positions, TP/SL/trailing, fee-aware
//! mark-to-market, and exit intents. Positions are the live book the
//! daily report reads.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-17-positions.md` and
//! `plans/ss-2026-11-15/file-tree/17-positions.md` for the full spec
//! this crate implements.
//!
//! **This crate never signs, sends, or launches anything.** It tracks
//! state (what is open, what it is worth, when it should exit) and
//! hands back an [`ExitIntent`] a strategy/lander loop decides what to
//! do with — the same "typed recommendation, not an action" boundary
//! `types::intent`'s own doc comment draws for every intent type. No
//! key, signer, or kill-switch dependency anywhere in this crate.

#![forbid(unsafe_code)]

mod book;
mod error;
mod exits;
mod mark;
mod max_hold;
mod pnl;
mod tpsl;
mod trailing;

pub mod perp;

pub use book::{ManagedPosition, PositionBook, PositionKey};
pub use error::{PositionError, PositionResult};
pub use exits::{DefaultExitPolicy, ExitIntent, ExitPolicy, ExitReason};
pub use mark::{stamp_current_slot, Mark, MarkKind};
pub use max_hold::MaxHoldPolicy;
pub use perp::PerpPosition;
pub use pnl::PositionPnl;
pub use tpsl::TpSl;
pub use trailing::TrailingStop;

use std::sync::Arc;

use chrono::{DateTime, Utc};

use types::{FeeLine, Fill, Mint, Position, PositionId, Side, TipLine, UsdMicros, Venue};

/// Everything a strategy/report/dashboard needs from the live position
/// book. Object-safe (no generics), the same convention
/// `storage::Store`/`rpc::RpcPool`/`risk::RiskChecker` already use.
pub trait PositionManager: Send + Sync {
    /// Opens a brand-new position. Eight parameters, not a builder
    /// struct: every one is an independent, always-relevant input a
    /// caller already has in hand at the one call site that opens a
    /// position (a strategy deciding to buy already knows all eight),
    /// so a params struct would only add an extra type with no real
    /// grouping to show for it.
    #[allow(clippy::too_many_arguments)]
    fn open(
        &self,
        venue: Venue,
        mint: Mint,
        side: Side,
        size_token_amount: u64,
        entry_price_usd_micros: UsdMicros,
        tp_sl: Option<TpSl>,
        trailing_stop: Option<TrailingStop>,
        max_hold: Option<MaxHoldPolicy>,
    ) -> PositionResult<ManagedPosition>;

    /// Applies an executed [`types::Fill`] to an already-open position:
    /// a fill on the same side averages in (grows the position); a
    /// fill on the opposite side reduces it (and realizes P&L on the
    /// reduced portion), closing it once the reduction reaches zero
    /// remaining size.
    fn add_fill(&self, id: PositionId, fill: &Fill) -> PositionResult<ManagedPosition>;

    fn apply_mark(&self, id: PositionId, mark: Mark) -> PositionResult<ManagedPosition>;

    fn record_fee(&self, id: PositionId, fee: &FeeLine) -> PositionResult<ManagedPosition>;

    fn record_tip(&self, id: PositionId, tip: &TipLine) -> PositionResult<ManagedPosition>;

    /// Fully closes the remaining open size at `exit_price_usd_micros`,
    /// realizing whatever P&L that leaves.
    fn close(
        &self,
        id: PositionId,
        exit_price_usd_micros: UsdMicros,
        closed_at: DateTime<Utc>,
    ) -> PositionResult<ManagedPosition>;

    fn get(&self, id: PositionId) -> PositionResult<ManagedPosition>;

    fn open_positions(&self) -> Vec<ManagedPosition>;

    fn pnl(&self, id: PositionId) -> PositionResult<PositionPnl>;

    /// Runs this manager's [`ExitPolicy`] over every open position and
    /// returns every resulting [`ExitIntent`], for the strategy/lander
    /// loop to act on. Never mutates the book itself — ratcheting the
    /// trailing stop happens in [`Self::apply_mark`], not here.
    fn evaluate_exits(&self, now: DateTime<Utc>) -> PositionResult<Vec<ExitIntent>>;
}

/// Applies a reducing fill: shrinks `managed`'s open size by
/// `reduced_size`, realizes the P&L on that portion at `exit_price`,
/// and closes the position once nothing remains open.
fn apply_reduce(
    managed: &mut ManagedPosition,
    reduced_size: u64,
    exit_price_usd_micros: UsdMicros,
    closed_at: DateTime<Utc>,
) -> PositionResult<()> {
    let realized = pnl::realized_usd_micros(
        managed.position.side,
        reduced_size,
        managed.position.avg_entry_price_usd_micros,
        exit_price_usd_micros,
    )?;
    managed.realized_usd_micros = (managed.realized_usd_micros + realized)
        .map_err(|_| PositionError::overflow("apply_reduce_realized"))?;
    managed.position.size_token_amount = managed
        .position
        .size_token_amount
        .checked_sub(reduced_size)
        .ok_or(PositionError::overflow("apply_reduce_size"))?;
    if managed.position.size_token_amount == 0 {
        managed.position.closed_at = Some(closed_at);
    }
    Ok(())
}

/// The one real implementation: an in-memory [`PositionBook`] behind an
/// [`ExitPolicy`] (default: [`DefaultExitPolicy`]).
pub struct DefaultPositionManager {
    book: PositionBook,
    exit_policy: Box<dyn ExitPolicy>,
}

impl std::fmt::Debug for DefaultPositionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DefaultPositionManager")
            .field("book", &self.book)
            .finish()
    }
}

impl Default for DefaultPositionManager {
    fn default() -> Self {
        Self {
            book: PositionBook::new(),
            exit_policy: Box::new(DefaultExitPolicy),
        }
    }
}

impl DefaultPositionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Same as [`Self::new`], but every open/fill/close also persists a
    /// [`storage::ReportRow`]-free [`types::Position`] snapshot via
    /// `storage::Store::put_position_snapshot` — the exact write-through
    /// `storage/positions.rs`'s own doc comment describes as this
    /// crate's job — **and** the book starts pre-loaded from whatever
    /// `store` already has: `store.latest_position_snapshots()`'s own
    /// most-recent-per-id rows, for every position still open, go
    /// straight into the new book via [`crate::book::PositionBook::
    /// hydrate`] before this constructor returns.
    ///
    /// This is the fix for the real gap `plans/memetrader.md`'s
    /// 2026-11-25 entry traced `/pnl`/`/positions` always reading
    /// `$0`/empty back to: every prior caller of `with_store`-shaped
    /// construction built a brand new, empty, in-memory book on every
    /// process start, so a fresh `memetrader-api`/`cli`/`memetrader-mcp`
    /// process never saw what the previous process's `paper --live`
    /// run had already booked, even though the write side was already
    /// persisting it correctly.
    pub fn with_store(store: Arc<dyn storage::Store>) -> PositionResult<Self> {
        let snapshots = store.latest_position_snapshots()?;
        let book = PositionBook::with_store(store);
        book.hydrate(&snapshots)?;
        Ok(Self {
            book,
            exit_policy: Box::new(DefaultExitPolicy),
        })
    }

    /// Swaps in a non-default [`ExitPolicy`] (e.g. a strategy-specific
    /// one from a future `strategy` crate).
    pub fn with_exit_policy(mut self, exit_policy: Box<dyn ExitPolicy>) -> Self {
        self.exit_policy = exit_policy;
        self
    }
}

impl PositionManager for DefaultPositionManager {
    #[allow(clippy::too_many_arguments)]
    fn open(
        &self,
        venue: Venue,
        mint: Mint,
        side: Side,
        size_token_amount: u64,
        entry_price_usd_micros: UsdMicros,
        tp_sl: Option<TpSl>,
        trailing_stop: Option<TrailingStop>,
        max_hold: Option<MaxHoldPolicy>,
    ) -> PositionResult<ManagedPosition> {
        if size_token_amount == 0 {
            return Err(PositionError::invalid(
                "size_token_amount",
                "must be greater than zero to open a position",
            ));
        }
        let position = Position {
            id: PositionId::new(),
            venue,
            mint: Some(mint),
            symbol: None,
            side,
            size_token_amount,
            avg_entry_price_usd_micros: entry_price_usd_micros,
            opened_at: Utc::now(),
            closed_at: None,
        };
        tracing::info!(venue = %venue, mint = %mint, side = %side, "positions: opening");
        self.book.open(position, tp_sl, trailing_stop, max_hold)
    }

    fn add_fill(&self, id: PositionId, fill: &Fill) -> PositionResult<ManagedPosition> {
        if fill.filled_token_amount == 0 {
            return Err(PositionError::ZeroSizeFill(id));
        }
        self.book.update_with(id, |managed| {
            if managed.position.closed_at.is_some() {
                return Err(PositionError::AlreadyClosed(id));
            }
            let position_side = managed.position.side;
            if fill.side == position_side {
                // Averages in: grows the position.
                let new_avg = types::average_in(
                    managed.position.size_token_amount,
                    managed.position.avg_entry_price_usd_micros,
                    fill.filled_token_amount,
                    fill.price_usd_micros,
                )?;
                managed.position.size_token_amount = managed
                    .position
                    .size_token_amount
                    .checked_add(fill.filled_token_amount)
                    .ok_or(PositionError::overflow("add_fill_grow_size"))?;
                managed.position.avg_entry_price_usd_micros = new_avg;
                Ok(())
            } else if fill.side == position_side.opposite() {
                // Reduces (or fully closes) the position.
                if fill.filled_token_amount > managed.position.size_token_amount {
                    return Err(PositionError::OverFill {
                        id,
                        fill_size: fill.filled_token_amount,
                        open_size: managed.position.size_token_amount,
                    });
                }
                apply_reduce(
                    managed,
                    fill.filled_token_amount,
                    fill.price_usd_micros,
                    fill.filled_at,
                )
            } else {
                Err(PositionError::SideMismatch {
                    id,
                    fill_side: fill.side,
                    position_side,
                })
            }
        })
    }

    fn apply_mark(&self, id: PositionId, mark: Mark) -> PositionResult<ManagedPosition> {
        let fee_adjusted = mark.fee_adjusted_price()?;
        self.book.update_with(id, |managed| {
            if let Some(trailing) = managed.trailing_stop.as_mut() {
                trailing.update(fee_adjusted)?;
            }
            managed.last_mark = Some(mark);
            Ok(())
        })
    }

    fn record_fee(&self, id: PositionId, fee: &FeeLine) -> PositionResult<ManagedPosition> {
        self.book.update_with(id, |managed| {
            managed.fees_usd_micros = (managed.fees_usd_micros + fee.amount_usd_micros)
                .map_err(|_| PositionError::overflow("record_fee"))?;
            Ok(())
        })
    }

    fn record_tip(&self, id: PositionId, tip: &TipLine) -> PositionResult<ManagedPosition> {
        self.book.update_with(id, |managed| {
            managed.tips_usd_micros = (managed.tips_usd_micros + tip.amount_usd_micros)
                .map_err(|_| PositionError::overflow("record_tip"))?;
            Ok(())
        })
    }

    fn close(
        &self,
        id: PositionId,
        exit_price_usd_micros: UsdMicros,
        closed_at: DateTime<Utc>,
    ) -> PositionResult<ManagedPosition> {
        self.book.update_with(id, |managed| {
            if managed.position.closed_at.is_some() {
                return Err(PositionError::AlreadyClosed(id));
            }
            let remaining = managed.position.size_token_amount;
            apply_reduce(managed, remaining, exit_price_usd_micros, closed_at)
        })
    }

    fn get(&self, id: PositionId) -> PositionResult<ManagedPosition> {
        self.book.get(id)
    }

    fn open_positions(&self) -> Vec<ManagedPosition> {
        self.book.open_positions()
    }

    fn pnl(&self, id: PositionId) -> PositionResult<PositionPnl> {
        let managed = self.book.get(id)?;
        let mark_price = match &managed.last_mark {
            Some(mark) => mark.fee_adjusted_price()?,
            // No mark observed yet: unrealized P&L is reported as zero
            // rather than guessed, by marking at the entry price itself.
            None => managed.position.avg_entry_price_usd_micros,
        };
        pnl::snapshot(&managed, mark_price)
    }

    fn evaluate_exits(&self, now: DateTime<Utc>) -> PositionResult<Vec<ExitIntent>> {
        let mut intents = Vec::new();
        for managed in self.book.open_positions() {
            if let Some(intent) = self.exit_policy.evaluate(&managed, now)? {
                intents.push(intent);
            }
        }
        Ok(intents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    fn fixture_mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn opening_a_zero_size_position_is_rejected() {
        let manager = DefaultPositionManager::new();
        let result = manager.open(
            Venue::Pump,
            fixture_mint(),
            Side::Buy,
            0,
            usd(1.0),
            None,
            None,
            None,
        );
        assert!(result.is_err());
    }

    #[test]
    fn opening_then_getting_round_trips_the_same_position() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fetched = manager.get(managed.position.id).unwrap();
        assert_eq!(fetched.position.id, managed.position.id);
        assert_eq!(manager.open_positions().len(), 1);
    }

    #[test]
    fn a_same_side_fill_averages_in_and_grows_size() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fill = Fill {
            intent_id: types::IntentId::new(),
            side: Side::Buy,
            price_usd_micros: usd(2.0),
            filled_token_amount: 1_000,
            filled_at: Utc::now(),
            signature: None,
        };
        let updated = manager.add_fill(managed.position.id, &fill).unwrap();
        assert_eq!(updated.position.size_token_amount, 2_000);
        assert_eq!(updated.position.avg_entry_price_usd_micros, usd(1.5));
    }

    #[test]
    fn an_opposite_side_fill_reduces_and_realizes_pnl() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fill = Fill {
            intent_id: types::IntentId::new(),
            side: Side::Sell,
            price_usd_micros: usd(1.5),
            filled_token_amount: 400,
            filled_at: Utc::now(),
            signature: None,
        };
        let updated = manager.add_fill(managed.position.id, &fill).unwrap();
        assert_eq!(updated.position.size_token_amount, 600);
        assert_eq!(updated.realized_usd_micros, usd(200.0));
        assert!(updated.position.is_open());
    }

    #[test]
    fn reducing_the_full_size_closes_the_position() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fill = Fill {
            intent_id: types::IntentId::new(),
            side: Side::Sell,
            price_usd_micros: usd(1.2),
            filled_token_amount: 1_000,
            filled_at: Utc::now(),
            signature: None,
        };
        let updated = manager.add_fill(managed.position.id, &fill).unwrap();
        assert!(!updated.position.is_open());
        assert_eq!(updated.realized_usd_micros, usd(200.0));
    }

    #[test]
    fn an_overfill_is_rejected_and_does_not_mutate_the_position() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fill = Fill {
            intent_id: types::IntentId::new(),
            side: Side::Sell,
            price_usd_micros: usd(1.0),
            filled_token_amount: 2_000,
            filled_at: Utc::now(),
            signature: None,
        };
        let result = manager.add_fill(managed.position.id, &fill);
        assert!(matches!(result, Err(PositionError::OverFill { .. })));
        assert_eq!(
            manager
                .get(managed.position.id)
                .unwrap()
                .position
                .size_token_amount,
            1_000
        );
    }

    #[test]
    fn a_fill_on_the_wrong_side_entirely_is_a_side_mismatch() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let fill = Fill {
            intent_id: types::IntentId::new(),
            side: Side::Long,
            price_usd_micros: usd(1.0),
            filled_token_amount: 100,
            filled_at: Utc::now(),
            signature: None,
        };
        let result = manager.add_fill(managed.position.id, &fill);
        assert!(matches!(result, Err(PositionError::SideMismatch { .. })));
    }

    #[test]
    fn record_fee_and_tip_accumulate_and_pnl_reflects_them() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        manager
            .record_fee(
                managed.position.id,
                &FeeLine {
                    label: "jupiter_fee".to_string(),
                    amount_usd_micros: usd(0.5),
                },
            )
            .unwrap();
        manager
            .record_tip(
                managed.position.id,
                &TipLine {
                    amount_usd_micros: usd(0.1),
                    landed: true,
                },
            )
            .unwrap();
        let pnl = manager.pnl(managed.position.id).unwrap();
        assert_eq!(pnl.fees_usd_micros, usd(0.5));
        assert_eq!(pnl.tips_usd_micros, usd(0.1));
        assert_eq!(pnl.net_usd_micros().unwrap(), usd(-0.6));
    }

    #[test]
    fn close_fully_realizes_and_marks_the_position_closed() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        let closed = manager
            .close(managed.position.id, usd(1.1), Utc::now())
            .unwrap();
        assert!(!closed.position.is_open());
        assert_eq!(closed.realized_usd_micros, usd(100.0));
        assert!(matches!(
            manager.close(managed.position.id, usd(1.1), Utc::now()),
            Err(PositionError::AlreadyClosed(_))
        ));
    }

    #[test]
    fn evaluate_exits_surfaces_a_take_profit_hit_after_apply_mark() {
        let manager = DefaultPositionManager::new();
        let managed = manager
            .open(
                Venue::Pump,
                fixture_mint(),
                Side::Buy,
                1_000,
                usd(1.0),
                Some(TpSl::take_profit_only(usd(2.0))),
                None,
                None,
            )
            .unwrap();
        manager
            .apply_mark(managed.position.id, Mark::new(usd(2.5), MarkKind::Mid, 0))
            .unwrap();
        let intents = manager.evaluate_exits(Utc::now()).unwrap();
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].reason, ExitReason::TakeProfit);
        assert_eq!(intents[0].position_id, managed.position.id);
    }

    /// Real regression test for the exact gap `plans/memetrader.md`'s
    /// 2026-11-25 entry found: a position opened by one
    /// `with_store`-backed manager must still be there, with its real
    /// size/price/fees, when a brand new manager opens the same store.
    #[test]
    fn a_position_opened_with_one_store_backed_manager_survives_into_a_fresh_one() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("hydrate.redb");
        let mint = fixture_mint();

        let store: std::sync::Arc<dyn storage::Store> =
            std::sync::Arc::new(storage::open(&db_path).unwrap());
        let first = DefaultPositionManager::with_store(std::sync::Arc::clone(&store)).unwrap();
        let opened = first
            .open(
                Venue::Pump,
                mint,
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        first
            .record_fee(
                opened.position.id,
                &types::FeeLine {
                    label: "jupiter_fee".to_string(),
                    amount_usd_micros: usd(0.3),
                },
            )
            .unwrap();
        drop(first);

        // A brand new manager over the *same* store, the same shape
        // `cli::build_server`/`api::build_state` build on every fresh
        // process start.
        let second = DefaultPositionManager::with_store(store).unwrap();
        let open_positions = second.open_positions();
        assert_eq!(open_positions.len(), 1);
        assert_eq!(open_positions[0].position.id, opened.position.id);
        assert_eq!(open_positions[0].position.size_token_amount, 1_000);
        assert_eq!(open_positions[0].fees_usd_micros, usd(0.3));

        // `get` by the same id works too, not just the open-positions list.
        let fetched = second.get(opened.position.id).unwrap();
        assert_eq!(fetched.position.avg_entry_price_usd_micros, usd(1.0));
    }

    #[test]
    fn a_closed_position_is_not_rehydrated_into_the_open_book() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("hydrate_closed.redb");
        let mint = fixture_mint();

        let store: std::sync::Arc<dyn storage::Store> =
            std::sync::Arc::new(storage::open(&db_path).unwrap());
        let first = DefaultPositionManager::with_store(std::sync::Arc::clone(&store)).unwrap();
        let opened = first
            .open(
                Venue::Pump,
                mint,
                Side::Buy,
                1_000,
                usd(1.0),
                None,
                None,
                None,
            )
            .unwrap();
        first
            .close(opened.position.id, usd(1.1), Utc::now())
            .unwrap();
        drop(first);

        let second = DefaultPositionManager::with_store(store).unwrap();
        assert!(second.open_positions().is_empty());
    }
}
