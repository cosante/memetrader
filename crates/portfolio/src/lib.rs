//! `portfolio`: portfolio state — equity, cash, exposure, and
//! drawdown across every position `positions` is tracking. The
//! compounding base `sizing` and `report` read.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-22-portfolio.md` and
//! `plans/ss-2026-11-15/file-tree/22-portfolio.md` for the full spec
//! this crate implements.
//!
//! **This crate never signs, sends, or launches anything.** It only
//! aggregates what [`positions::PositionManager`] already tracks into
//! a single equity number, an exposure breakdown, and a drawdown
//! series — the same "typed state, not an action" boundary every
//! other reporting-shaped crate in this workspace keeps. No key,
//! signer, or kill-switch dependency anywhere in this crate.

#![forbid(unsafe_code)]

pub mod drawdown;
pub mod equity;
mod error;
pub mod exposure;
pub mod snapshot;
pub mod targets;

pub use drawdown::{compute_drawdown, daily_drawdown, Drawdown};
pub use equity::{Equity, EquityPoint};
pub use error::{PortfolioError, PortfolioResult};
pub use exposure::{compute_exposure, Exposure, MintExposure, VenueExposure};
pub use snapshot::Snapshot;
pub use targets::{Allocation, TargetAllocations};

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use positions::PositionManager;
use types::UsdMicros;

/// Everything a strategy/sizer/report/dashboard needs from the live
/// portfolio. Object-safe (no generics), the same convention
/// `positions::PositionManager`/`storage::Store`/`rpc::RpcPool`
/// already use.
pub trait PortfolioView: Send + Sync {
    fn cash_usd_micros(&self) -> UsdMicros;

    /// Current equity: cash plus every tracked position's net P&L.
    fn equity(&self) -> PortfolioResult<Equity>;

    /// Gross/net exposure by venue and by mint, over every currently
    /// open position.
    fn exposure(&self) -> PortfolioResult<Exposure>;

    /// Drawdown over whatever equity history this view has recorded
    /// so far via [`Self::record_equity_point`].
    /// [`PortfolioError::NoHistory`] if nothing has been recorded yet.
    fn drawdown(&self) -> PortfolioResult<Drawdown>;

    /// Appends the current equity as one more point in this view's
    /// in-memory history, for [`Self::drawdown`] to read later.
    /// Callers (a report loop, a sizer tick) decide how often to call
    /// this — this crate has no timer of its own.
    fn record_equity_point(&self) -> PortfolioResult<EquityPoint>;

    /// Builds a [`Snapshot`] bundling the current equity, exposure,
    /// and (when history exists) drawdown, without persisting it.
    fn snapshot(&self) -> PortfolioResult<Snapshot>;

    /// The current target allocation set, if the caller has set one
    /// via [`DefaultPortfolio::set_targets`]. `None` means "no targets
    /// configured yet", never an implicit all-cash target.
    fn targets(&self) -> Option<TargetAllocations>;

    /// Replaces the cash balance this view reports — see
    /// [`DefaultPortfolio::set_cash`]'s own doc comment. On the
    /// trait, not just the concrete type, so a caller holding only
    /// `Arc<dyn PortfolioView>` (every MCP tool, `cli`'s `paper
    /// --live`) can still fold a real fill's cash effect in, without
    /// downcasting.
    fn set_cash(&self, cash_usd_micros: UsdMicros);
}

/// The one real [`PortfolioView`] implementation: wraps an
/// `Arc<dyn PositionManager>` plus this crate's own small bits of
/// state (`cash`, equity history, optional target allocations) that
/// have nowhere else to live.
pub struct DefaultPortfolio {
    positions: Arc<dyn PositionManager>,
    cash_usd_micros: Mutex<UsdMicros>,
    history: Mutex<Vec<EquityPoint>>,
    targets: Mutex<Option<TargetAllocations>>,
    store: Option<Arc<dyn storage::Store>>,
}

impl DefaultPortfolio {
    pub fn new(positions: Arc<dyn PositionManager>, cash_usd_micros: UsdMicros) -> Self {
        Self {
            positions,
            cash_usd_micros: Mutex::new(cash_usd_micros),
            history: Mutex::new(Vec::new()),
            targets: Mutex::new(None),
            store: None,
        }
    }

    /// Same as [`Self::new`], but the starting cash comes from
    /// `store.portfolio_cash()` when that store already has a real
    /// balance recorded (a process reading a store a prior `paper
    /// --live` run already wrote to) — `default_cash_usd_micros` is
    /// only ever used the first time a given store is opened, never as
    /// a silent reset on every later restart. Every [`Self::set_cash`]
    /// call on the result also persists through `store`, best-effort
    /// (a persistence failure is logged, not propagated — the same
    /// "never let a secondary write fail the primary call" convention
    /// `positions::book::PositionBook::persist` already uses for its
    /// own write-through).
    pub fn with_store(
        positions: Arc<dyn PositionManager>,
        store: Arc<dyn storage::Store>,
        default_cash_usd_micros: UsdMicros,
    ) -> PortfolioResult<Self> {
        let cash = store.portfolio_cash()?.unwrap_or(default_cash_usd_micros);
        Ok(Self {
            positions,
            cash_usd_micros: Mutex::new(cash),
            history: Mutex::new(Vec::new()),
            targets: Mutex::new(None),
            store: Some(store),
        })
    }

    pub fn set_targets(&self, targets: TargetAllocations) {
        *self.targets.lock().expect("portfolio targets lock") = Some(targets);
    }

    fn equity_at(&self, now: DateTime<Utc>) -> PortfolioResult<Equity> {
        let cash = *self.cash_usd_micros.lock().expect("portfolio cash lock");
        let open = self.positions.open_positions();
        let mut pnls = Vec::with_capacity(open.len());
        for managed in &open {
            pnls.push(self.positions.pnl(managed.position.id)?);
        }
        Equity::from_positions(cash, &pnls, now)
    }
}

impl PortfolioView for DefaultPortfolio {
    fn cash_usd_micros(&self) -> UsdMicros {
        *self.cash_usd_micros.lock().expect("portfolio cash lock")
    }

    fn equity(&self) -> PortfolioResult<Equity> {
        self.equity_at(Utc::now())
    }

    fn exposure(&self) -> PortfolioResult<Exposure> {
        let open = self.positions.open_positions();
        compute_exposure(&open)
    }

    fn drawdown(&self) -> PortfolioResult<Drawdown> {
        let history = self.history.lock().expect("portfolio history lock");
        compute_drawdown(&history)
    }

    fn record_equity_point(&self) -> PortfolioResult<EquityPoint> {
        let equity = self.equity()?;
        let point = EquityPoint::from_equity(&equity)?;
        self.history
            .lock()
            .expect("portfolio history lock")
            .push(point);
        Ok(point)
    }

    fn snapshot(&self) -> PortfolioResult<Snapshot> {
        let equity = self.equity()?;
        let exposure = self.exposure()?;
        let drawdown = self.drawdown().ok();
        Ok(Snapshot::new(equity, exposure, drawdown, Utc::now()))
    }

    fn targets(&self) -> Option<TargetAllocations> {
        self.targets.lock().expect("portfolio targets lock").clone()
    }

    /// Replaces the cash balance this view reports (e.g. after a
    /// deposit/withdrawal the owner made outside the trading loop, or
    /// after folding a completed paper run's real fills into the
    /// shared book — see `cli`'s `paper --live`). Persists through
    /// `store` when one is configured (see [`DefaultPortfolio::
    /// with_store`]).
    fn set_cash(&self, cash_usd_micros: UsdMicros) {
        *self.cash_usd_micros.lock().expect("portfolio cash lock") = cash_usd_micros;
        if let Some(store) = &self.store {
            if let Err(e) = store.set_portfolio_cash(cash_usd_micros) {
                tracing::warn!(error = %e, "portfolio: failed to persist cash balance");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use positions::{DefaultPositionManager, TpSl};
    use types::{Mint, Side, Venue};

    use super::*;

    fn manager() -> Arc<dyn PositionManager> {
        Arc::new(DefaultPositionManager::new())
    }

    fn mint() -> Mint {
        Mint::legacy(solana_sdk::pubkey::Pubkey::new_unique())
    }

    #[test]
    fn a_fresh_portfolio_with_no_positions_reports_cash_as_equity() {
        let portfolio = DefaultPortfolio::new(manager(), UsdMicros::from_usd(1_000.0).unwrap());
        let equity = portfolio.equity().unwrap();
        assert_eq!(
            equity.total_usd_micros().unwrap(),
            UsdMicros::from_usd(1_000.0).unwrap()
        );
    }

    #[test]
    fn opening_a_profitable_position_raises_equity_above_cash() {
        let pm = manager();
        let portfolio =
            DefaultPortfolio::new(Arc::clone(&pm), UsdMicros::from_usd(1_000.0).unwrap());

        let managed = pm
            .open(
                Venue::Pump,
                mint(),
                Side::Buy,
                1_000,
                UsdMicros::from_usd(1.0).unwrap(),
                Some(TpSl::take_profit_only(UsdMicros::from_usd(2.0).unwrap())),
                None,
                None,
            )
            .unwrap();
        pm.apply_mark(
            managed.position.id,
            positions::Mark::new(
                UsdMicros::from_usd(2.0).unwrap(),
                positions::MarkKind::Mid,
                0,
            ),
        )
        .unwrap();

        let equity = portfolio.equity().unwrap();
        // 1000 open-cash + 1000 unrealized (1000 tokens * $1 gain) = 2000.
        assert_eq!(
            equity.total_usd_micros().unwrap(),
            UsdMicros::from_usd(2_000.0).unwrap()
        );
    }

    #[test]
    fn recording_equity_points_over_time_makes_drawdown_computable() {
        let portfolio = DefaultPortfolio::new(manager(), UsdMicros::from_usd(500.0).unwrap());
        assert!(matches!(
            portfolio.drawdown(),
            Err(PortfolioError::NoHistory)
        ));
        portfolio.record_equity_point().unwrap();
        assert!(portfolio.drawdown().is_ok());
    }

    #[test]
    fn no_targets_set_reports_none_not_an_empty_default() {
        let portfolio = DefaultPortfolio::new(manager(), UsdMicros::ZERO);
        assert!(portfolio.targets().is_none());
    }

    #[test]
    fn snapshot_bundles_equity_and_exposure_together() {
        let portfolio = DefaultPortfolio::new(manager(), UsdMicros::from_usd(250.0).unwrap());
        let snapshot = portfolio.snapshot().unwrap();
        assert_eq!(
            snapshot.equity.total_usd_micros().unwrap(),
            UsdMicros::from_usd(250.0).unwrap()
        );
        assert!(snapshot.drawdown.is_none());
    }

    #[test]
    fn with_store_falls_back_to_the_default_on_a_brand_new_store() {
        let dir = tempfile::tempdir().unwrap();
        let store: Arc<dyn storage::Store> =
            Arc::new(storage::open(dir.path().join("fresh.redb")).unwrap());
        let portfolio =
            DefaultPortfolio::with_store(manager(), store, UsdMicros::from_usd(1_000.0).unwrap())
                .unwrap();
        assert_eq!(
            portfolio.cash_usd_micros(),
            UsdMicros::from_usd(1_000.0).unwrap()
        );
    }

    #[test]
    fn set_cash_persists_and_a_fresh_portfolio_over_the_same_store_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cash.redb");
        let store: Arc<dyn storage::Store> = Arc::new(storage::open(&db_path).unwrap());

        let first =
            DefaultPortfolio::with_store(manager(), Arc::clone(&store), UsdMicros::ZERO).unwrap();
        first.set_cash(UsdMicros::from_usd(-63.6).unwrap());

        let second =
            DefaultPortfolio::with_store(manager(), store, UsdMicros::from_usd(1_000.0).unwrap())
                .unwrap();
        // Not the `1_000.0` default — the real persisted balance.
        assert_eq!(
            second.cash_usd_micros(),
            UsdMicros::from_usd(-63.6).unwrap()
        );
    }
}
