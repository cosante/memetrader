//! Paper mark vs. live submit, with policy/kill-switch caps enforced
//! in the *settle* asset (ApeX Omni perps settle in USDC, not SOL — so
//! this module checks `policy::Budget`'s USD-denominated daily trading
//! line, not `policy::Caps::max_lamports_per_trade`, which is
//! SOL-lamports and has no meaning for a USDC-settled perp order).
//!
//! **Paper mode never performs an HTTP call.** [`submit_order`]
//! branches on `types::Mode` *before* anything in this module touches
//! `crate::private`; see `tests/paper_no_http_order.rs`, which asserts
//! this end-to-end against a `wiremock` server that would fail the
//! test if it ever received a request.

use chrono::Utc;

use positions::PositionManager;
use storage::Store;
use types::{IdempotencyKey, Mode, Side, UsdMicros, Venue};

use crate::error::{ApexError, ApexResult};
use crate::{ApexFill, ApexInstrument};

/// One order this crate can submit. `client_order_id` doubles as the
/// idempotency key — the same value resubmitted twice (e.g. a retried
/// strategy loop) is rejected as a duplicate rather than silently
/// placed twice.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ApexOrder {
    pub client_order_id: String,
    pub symbol: String,
    pub side: Side,
    pub size_contracts: u64,
    /// `None` means a market order.
    pub limit_price_usd_micros: Option<UsdMicros>,
    pub reduce_only: bool,
}

impl ApexOrder {
    /// `size_contracts * limit_price_usd_micros`, falling back to
    /// `reference_price_usd_micros` (the current mark/ticker) for a
    /// market order with no limit price of its own — the notional this
    /// crate checks against policy caps either way.
    pub fn notional_usd_micros(
        &self,
        reference_price_usd_micros: UsdMicros,
    ) -> ApexResult<UsdMicros> {
        let price = self
            .limit_price_usd_micros
            .unwrap_or(reference_price_usd_micros);
        let value = (self.size_contracts as i128)
            .checked_mul(price.0 as i128)
            .ok_or_else(|| ApexError::InvalidOrder("order notional overflowed".to_string()))?;
        if value > i64::MAX as i128 {
            return Err(ApexError::InvalidOrder(
                "order notional overflowed".to_string(),
            ));
        }
        Ok(UsdMicros(value as i64))
    }
}

/// What submitting [`ApexOrder`] actually did.
#[derive(Debug, Clone, PartialEq)]
pub enum ApexOrderOutcome {
    /// Never left this process: a synthetic fill at the reference
    /// price, recorded as if it happened. `types::Mode::Replay` and
    /// `types::Mode::Paper` both produce this — see `types::Mode`'s own
    /// doc comment for why neither ever touches a live signer or send
    /// path.
    Paper(ApexFill),
    /// Accepted by ApeX Omni's private REST order endpoint. The real
    /// fill (price, size, fee) arrives later over the private WS/REST
    /// fills feed — out of scope for this crate's `submit_order`, which
    /// only reports acceptance.
    LiveAccepted { venue_order_id: String },
}

/// Everything [`guard_live_submit`] needs to decide whether a live
/// order is allowed at all, gathered into one borrow so a caller
/// builds it once per call rather than threading four separate
/// references through every function signature.
pub struct LiveOrderGuard<'a> {
    pub store: &'a dyn Store,
    pub kill: &'a dyn kill::KillSwitch,
    pub policy: &'a dyn policy::PolicySnapshot,
    pub positions: &'a dyn PositionManager,
}

/// Synthesizes a paper fill for `order` at `reference_price_usd_micros`
/// (the venue's current ticker/mark) — zero fee, immediate, full size.
/// Never touches `crate::private`, `signer`, or the network.
pub fn paper_fill(order: &ApexOrder, reference_price_usd_micros: UsdMicros) -> ApexFill {
    let price = order
        .limit_price_usd_micros
        .unwrap_or(reference_price_usd_micros);
    ApexFill {
        order_id: order.client_order_id.clone(),
        symbol: order.symbol.clone(),
        side: order.side,
        size_contracts: order.size_contracts,
        price_usd_micros: price,
        fee_usd_micros: UsdMicros::ZERO,
        filled_at: Utc::now(),
    }
}

/// Checks every live-order guard: the idempotency key has not already
/// been claimed, the kill switch is clear, `policy::Caps::max_open_positions`
/// is not already at its limit, and `notional_usd_micros` fits inside
/// `policy::Budget::trading_usd_micros_per_day`'s single-order line (a
/// cheap, conservative pre-check — the full cumulative-spend-so-far
/// ledger check is `report`/`promote`'s job, not this crate's; see
/// `policy::Budget::permits_trading_spend`'s own two-argument shape,
/// which this call always passes `UsdMicros::ZERO` already-spent).
///
/// Claims the idempotency key *before* any other check so a caller
/// that retries after a transient failure on an earlier check still
/// gets `DuplicateOrder` on the retry, never a second live attempt.
pub fn guard_live_submit(
    guard: &LiveOrderGuard<'_>,
    order: &ApexOrder,
    notional_usd_micros: UsdMicros,
) -> ApexResult<()> {
    let key = IdempotencyKey::new(format!("apex-order:{}", order.client_order_id))?;
    let outcome = guard.store.claim_idempotency_key(&key)?;
    if !outcome.is_first_attempt() {
        return Err(ApexError::DuplicateOrder(order.client_order_id.clone()));
    }

    if guard.kill.is_tripped()? {
        return Err(ApexError::Killed);
    }

    let caps = guard.policy.caps();
    let open = guard.positions.open_positions().len() as u32;
    if !order.reduce_only && !caps.permits_open_positions(open) {
        return Err(ApexError::CapExceeded("max_open_positions"));
    }

    let budget = guard.policy.budget();
    if !order.reduce_only && !budget.permits_trading_spend(UsdMicros::ZERO, notional_usd_micros) {
        return Err(ApexError::CapExceeded("trading_usd_micros_per_day"));
    }

    Ok(())
}

/// `instruments` lookup helper: the exact instrument `order.symbol`
/// refers to, or [`ApexError::UnknownInstrument`]. Every caller that
/// wants to validate `size_contracts`/`min_order_size_contracts`
/// before submitting should go through this rather than trusting a
/// caller-supplied symbol blindly.
pub fn find_instrument<'a>(
    instruments: &'a [ApexInstrument],
    symbol: &str,
) -> ApexResult<&'a ApexInstrument> {
    instruments
        .iter()
        .find(|i| i.symbol == symbol)
        .ok_or_else(|| ApexError::UnknownInstrument(symbol.to_string()))
}

/// Returns [`Venue::ApexOmni`] — a small helper so callers that only
/// have an [`ApexOrder`] in hand (no venue field of its own; every
/// order through this crate is implicitly ApeX Omni) can still log or
/// route by venue uniformly with `venues`/`positions` call sites that
/// do carry one.
pub fn order_venue(_order: &ApexOrder) -> Venue {
    Venue::ApexOmni
}

/// `types::Mode::Replay`/`types::Mode::Paper` go straight to
/// [`paper_fill`]; `types::Mode::Live` requires `guard` and returns an
/// error from [`guard_live_submit`] without ever reaching
/// `crate::private` if any check fails. This function itself still
/// never performs an HTTP call either way — see
/// `tests/paper_no_http_order.rs` and this crate's `README.md` for why
/// the actual live HTTP POST stays in `crate::private`, one call site
/// downstream of this gate, never inlined here.
pub fn precheck_submit(
    mode: Mode,
    guard: Option<&LiveOrderGuard<'_>>,
    order: &ApexOrder,
    reference_price_usd_micros: UsdMicros,
) -> ApexResult<ApexOrderOutcome> {
    if !mode.permits_live_send() {
        return Ok(ApexOrderOutcome::Paper(paper_fill(
            order,
            reference_price_usd_micros,
        )));
    }

    let guard = guard.ok_or_else(|| {
        ApexError::InvalidOrder("live mode requires a LiveOrderGuard".to_string())
    })?;
    let notional = order.notional_usd_micros(reference_price_usd_micros)?;
    guard_live_submit(guard, order, notional)?;

    // The guard passed; the actual signed HTTP POST happens in
    // `crate::private::ApexPrivateClient::submit_order`, which this
    // function deliberately does not call itself (see the doc comment
    // above) — this task never sends a live order, so there is no
    // `LiveAccepted` path reachable from this function alone.
    Err(ApexError::InvalidOrder(
        "live order guard passed; actual submission is crate::private's job, not reached here"
            .to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kill::KillSwitch;
    use std::path::PathBuf;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    fn sample_order() -> ApexOrder {
        ApexOrder {
            client_order_id: "order-1".to_string(),
            symbol: "BTC-USD".to_string(),
            side: Side::Long,
            size_contracts: 10,
            limit_price_usd_micros: None,
            reduce_only: false,
        }
    }

    #[test]
    fn paper_fill_uses_the_reference_price_when_no_limit_is_set() {
        let order = sample_order();
        let fill = paper_fill(&order, usd(100.0));
        assert_eq!(fill.price_usd_micros, usd(100.0));
        assert_eq!(fill.fee_usd_micros, UsdMicros::ZERO);
        assert_eq!(fill.size_contracts, 10);
    }

    #[test]
    fn paper_fill_prefers_the_orders_own_limit_price() {
        let mut order = sample_order();
        order.limit_price_usd_micros = Some(usd(90.0));
        let fill = paper_fill(&order, usd(100.0));
        assert_eq!(fill.price_usd_micros, usd(90.0));
    }

    #[test]
    fn notional_falls_back_to_the_reference_price_for_a_market_order() {
        let order = sample_order();
        assert_eq!(order.notional_usd_micros(usd(100.0)).unwrap(), usd(1000.0));
    }

    #[test]
    fn replay_and_paper_modes_never_require_a_guard() {
        for mode in [Mode::Replay, Mode::Paper] {
            let outcome = precheck_submit(mode, None, &sample_order(), usd(100.0)).unwrap();
            assert!(matches!(outcome, ApexOrderOutcome::Paper(_)));
        }
    }

    #[test]
    fn live_mode_without_a_guard_is_rejected_rather_than_defaulting_to_paper() {
        let result = precheck_submit(Mode::Live, None, &sample_order(), usd(100.0));
        assert!(result.is_err());
    }

    fn unique_temp_db_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-apex-orders-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn unique_temp_kill_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-apex-orders-kill-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    struct NoPositions;
    impl PositionManager for NoPositions {
        fn open(
            &self,
            _venue: Venue,
            _mint: types::Mint,
            _side: Side,
            _size_token_amount: u64,
            _entry_price_usd_micros: UsdMicros,
            _tp_sl: Option<positions::TpSl>,
            _trailing_stop: Option<positions::TrailingStop>,
            _max_hold: Option<positions::MaxHoldPolicy>,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn add_fill(
            &self,
            _id: types::PositionId,
            _fill: &types::Fill,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn apply_mark(
            &self,
            _id: types::PositionId,
            _mark: positions::Mark,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn record_fee(
            &self,
            _id: types::PositionId,
            _fee: &types::FeeLine,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn record_tip(
            &self,
            _id: types::PositionId,
            _tip: &types::TipLine,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn close(
            &self,
            _id: types::PositionId,
            _exit_price_usd_micros: UsdMicros,
            _closed_at: chrono::DateTime<Utc>,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn get(
            &self,
            _id: types::PositionId,
        ) -> positions::PositionResult<positions::ManagedPosition> {
            unimplemented!("not exercised by this test")
        }
        fn open_positions(&self) -> Vec<positions::ManagedPosition> {
            Vec::new()
        }
        fn pnl(&self, _id: types::PositionId) -> positions::PositionResult<positions::PositionPnl> {
            unimplemented!("not exercised by this test")
        }
        fn evaluate_exits(
            &self,
            _now: chrono::DateTime<Utc>,
        ) -> positions::PositionResult<Vec<positions::ExitIntent>> {
            unimplemented!("not exercised by this test")
        }
    }

    #[test]
    fn guard_live_submit_rejects_when_the_kill_switch_is_tripped() {
        let db_path = unique_temp_db_path("kill-trip");
        let db = storage::open(&db_path).unwrap();
        let kill_path = unique_temp_kill_path("kill-trip");
        let kill = kill::FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()));
        kill.trip(kill::KillReason::OwnerManual { note: None })
            .unwrap();

        let policy = policy::Policy {
            mode: Mode::Live,
            kill_switch_path: kill_path.clone(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: policy::Budget::zero(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        let positions = NoPositions;

        let guard = LiveOrderGuard {
            store: &db,
            kill: &kill,
            policy: &policy,
            positions: &positions,
        };

        let result = guard_live_submit(&guard, &sample_order(), usd(1.0));
        assert!(matches!(result, Err(ApexError::Killed)));

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&kill_path);
    }

    #[test]
    fn guard_live_submit_rejects_a_resubmitted_client_order_id() {
        let db_path = unique_temp_db_path("dup");
        let db = storage::open(&db_path).unwrap();
        let kill_path = unique_temp_kill_path("dup");
        let kill = kill::FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()));

        let mut budget = policy::Budget::zero();
        budget.trading_usd_micros_per_day = usd(1_000_000.0);
        let policy = policy::Policy {
            mode: Mode::Live,
            kill_switch_path: kill_path.clone(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget,
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        let positions = NoPositions;

        let guard = LiveOrderGuard {
            store: &db,
            kill: &kill,
            policy: &policy,
            positions: &positions,
        };

        let order = sample_order();
        guard_live_submit(&guard, &order, usd(1.0)).expect("first attempt must succeed");
        let second = guard_live_submit(&guard, &order, usd(1.0));
        assert!(matches!(second, Err(ApexError::DuplicateOrder(_))));

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&kill_path);
    }

    #[test]
    fn guard_live_submit_rejects_a_notional_over_the_daily_budget_line() {
        let db_path = unique_temp_db_path("budget");
        let db = storage::open(&db_path).unwrap();
        let kill_path = unique_temp_kill_path("budget");
        let kill = kill::FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()));

        // Budget::zero() permits no trading spend at all.
        let policy = policy::Policy {
            mode: Mode::Live,
            kill_switch_path: kill_path.clone(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: policy::Budget::zero(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        let positions = NoPositions;

        let guard = LiveOrderGuard {
            store: &db,
            kill: &kill,
            policy: &policy,
            positions: &positions,
        };

        let result = guard_live_submit(&guard, &sample_order(), usd(1.0));
        assert!(matches!(
            result,
            Err(ApexError::CapExceeded("trading_usd_micros_per_day"))
        ));

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&kill_path);
    }

    #[test]
    fn a_reduce_only_order_skips_the_open_positions_and_budget_caps() {
        let db_path = unique_temp_db_path("reduce-only");
        let db = storage::open(&db_path).unwrap();
        let kill_path = unique_temp_kill_path("reduce-only");
        let kill = kill::FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()));

        let policy = policy::Policy {
            mode: Mode::Live,
            kill_switch_path: kill_path.clone(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: policy::Budget::zero(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        let positions = NoPositions;

        let guard = LiveOrderGuard {
            store: &db,
            kill: &kill,
            policy: &policy,
            positions: &positions,
        };

        let mut order = sample_order();
        order.reduce_only = true;
        guard_live_submit(&guard, &order, usd(1_000_000.0)).expect("reduce-only bypasses caps");

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&kill_path);
    }
}
