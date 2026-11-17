//! `sizing`: position sizing and compounding. Converts a
//! [`types::ScoredSignal`] into a [`SizeDecision`] inside the owner's
//! caps, with a fixed-notional/fixed-fraction basis
//! ([`fixed::FixedSizer`]) or a fractional-Kelly basis
//! ([`kelly::KellySizer`]).
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-20-sizing.md` and
//! `plans/ss-2026-11-15/file-tree/20-sizing.md` for the full spec this
//! crate implements.
//!
//! **This crate never signs, sends, or launches anything.** It hands
//! back a typed [`SizeDecision`] — how much, and why — the same
//! "typed recommendation, not an action" boundary `positions::exits`
//! and `risk`'s own doc comments draw. No key, signer, or kill-switch
//! dependency anywhere in this crate.
//!
//! Sits between `strategy` and `lander` (per this crate's own
//! `README.md`): a raw "all-in" trade intent has to pass through a
//! [`Sizer`] before it can reach an owner cap, a correlation guard, or
//! a compounding rule — there is no path for a strategy to skip this
//! crate and send a size directly.

#![forbid(unsafe_code)]

mod caps;
mod compound;
mod correlation;
mod error;
mod explain;
mod fixed;
mod kelly;

pub use caps::{apply_caps, max_notional_usd_micros, usd_to_lamports};
pub use compound::{CompoundingState, ProfitLockedCompounding};
pub use correlation::CorrelationGuard;
pub use error::{SizingError, SizingResult};
pub use fixed::{FixedBasis, FixedSizer};
pub use kelly::{KellyEstimate, KellySizer, MAX_ALLOWED_KELLY_FRACTION};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{Lamports, Mint, ScoredSignal, UsdMicros};

/// A validated fraction of equity: finite, within `[0, 1]`. The one
/// shared "how much of the book" unit every sizing basis
/// (`fixed`/`kelly`) and the compounding/correlation/caps pipeline
/// pass around, so a bug that would otherwise be "a negative size" or
/// "151% of equity" cannot be constructed at all.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fraction(f64);

impl Fraction {
    pub const ZERO: Fraction = Fraction(0.0);

    pub fn new(value: f64) -> SizingResult<Self> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(SizingError::invalid(
                "fraction",
                "must be finite and within [0, 1]",
            ));
        }
        Ok(Self(value))
    }

    pub fn value(self) -> f64 {
        self.0
    }

    /// `self * equity`, checked for overflow. Equity at or below zero
    /// (a book that is flat or underwater) always sizes to
    /// [`UsdMicros::ZERO`] rather than erroring — a sizer's job when
    /// there is nothing to size against is to say "zero", not to
    /// refuse to run.
    pub fn of(self, equity_usd_micros: UsdMicros) -> SizingResult<UsdMicros> {
        if equity_usd_micros.0 <= 0 {
            return Ok(UsdMicros::ZERO);
        }
        let scaled = equity_usd_micros.0 as f64 * self.0;
        if !scaled.is_finite() || scaled > i64::MAX as f64 {
            return Err(SizingError::overflow("fraction_of_equity"));
        }
        Ok(UsdMicros(scaled.round() as i64))
    }
}

/// Everything a [`Sizer`] reads from the live book. Bundles both
/// workspace dependencies this crate's own `Cargo.toml` declares for
/// exactly this reason: `portfolio` for equity/exposure, `positions`
/// for the one cap (`policy::Caps::max_open_positions`) that
/// `portfolio::PortfolioView` has no accessor for at all (it reports
/// aggregates, never a raw open-position count).
pub struct Book<'a> {
    pub portfolio: &'a dyn portfolio::PortfolioView,
    pub positions: &'a dyn positions::PositionManager,
}

impl<'a> Book<'a> {
    pub fn new(
        portfolio: &'a dyn portfolio::PortfolioView,
        positions: &'a dyn positions::PositionManager,
    ) -> Self {
        Self {
            portfolio,
            positions,
        }
    }
}

/// Grows or shrinks a base sizing fraction based on compounding state.
/// Implemented by [`ProfitLockedCompounding`] (the only real
/// implementation this crate ships) so a future rule (e.g. decaying
/// back down after a loss streak) can be swapped in without touching
/// any [`Sizer`] caller.
pub trait CompoundingRule: Send + Sync {
    /// Returns a multiplier (`1.0` when disabled or not yet
    /// profitable, `> 1.0` once compounding has real realized profit
    /// to grow from, never `< 1.0` for growth alone — a losing book
    /// shrinks only through the owner's caps, never through this
    /// trait).
    fn growth_multiplier(
        &self,
        state: &CompoundingState,
        current_equity_usd_micros: UsdMicros,
    ) -> SizingResult<f64>;
}

/// Converts a scored signal plus the live book and owner policy into a
/// [`SizeDecision`]. Implemented by [`FixedSizer`] and [`KellySizer`]
/// — the owner picks exactly one as "the" sizer for a running
/// strategy loop; this crate does not pick for them.
pub trait Sizer: Send + Sync {
    fn size(
        &self,
        signal: &ScoredSignal,
        book: &Book<'_>,
        policy: &SizingPolicy,
    ) -> SizingResult<SizeDecision>;
}

/// Everything a [`Sizer`] needs from the owner's policy to size a
/// trade: the lamports-native caps `policy::Caps` already defines,
/// plus the current SOL/USD price so this crate's USD-native equity
/// math can be compared against them. The price is never guessed or
/// defaulted inside this crate — a caller passes whatever real price
/// it already has on hand (from `rpc`/`decode`/`ingest`), the same way
/// `positions::Mark` requires a real observed price rather than
/// fetching one itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizingPolicy {
    pub caps: policy::Caps,
    pub sol_usd_price_usd_micros: UsdMicros,
}

/// One sizing decision: how much to risk on `mint`, and why. Every
/// multiplier applied along the way (compounding growth, a
/// correlation cut, the final owner-cap clamp) is recorded in
/// [`Self::explanation`] by [`explain::explain_decision`], so an agent
/// or the owner's audit log sees the full chain, not just the final
/// number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SizeDecision {
    pub mint: Mint,
    pub base_fraction: Fraction,
    pub compounding_multiplier: f64,
    pub correlation_cut_applied: bool,
    pub requested_usd_micros: UsdMicros,
    pub capped_usd_micros: UsdMicros,
    pub capped_lamports: Lamports,
    pub explanation: types::Explanation,
    pub decided_at: DateTime<Utc>,
}

/// The shared pipeline every [`Sizer`] impl in this crate runs once it
/// has its own base fraction: compounding growth, then the optional
/// correlation cut, then the owner's absolute caps — applied last and
/// never bypassed, per this crate's own `caps.rs` doc comment. Kept
/// here (not duplicated in `fixed.rs`/`kelly.rs`) so every `Sizer`
/// impl's final clamp behaves identically.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_pipeline(
    mint: Mint,
    equity_usd_micros: UsdMicros,
    base_fraction: Fraction,
    kelly_estimate: Option<&KellyEstimate>,
    compounding_rule: &dyn CompoundingRule,
    compounding_state: &CompoundingState,
    correlation: Option<&CorrelationGuard>,
    book: &Book<'_>,
    policy: &SizingPolicy,
) -> SizingResult<SizeDecision> {
    let multiplier = compounding_rule.growth_multiplier(compounding_state, equity_usd_micros)?;
    let requested = base_fraction.of(equity_usd_micros)?;
    let grown = scale_usd(requested, multiplier)?;

    let (after_correlation, correlation_cut_applied) = if let Some(guard) = correlation {
        let exposure = book.portfolio.exposure()?;
        let room = guard.remaining_room_usd_micros(mint, &exposure, equity_usd_micros)?;
        if grown.0 > room.0 {
            (room, true)
        } else {
            (grown, false)
        }
    } else {
        (grown, false)
    };

    let open_positions_count = book.positions.open_positions().len();
    let capped = caps::apply_caps(
        after_correlation,
        equity_usd_micros,
        open_positions_count,
        policy,
    )?;
    let capped_lamports = caps::usd_to_lamports(capped, policy.sol_usd_price_usd_micros)?;

    let explanation = explain::explain_decision(
        base_fraction,
        multiplier,
        kelly_estimate,
        correlation_cut_applied,
        requested,
        capped,
    );

    tracing::info!(
        mint = %mint,
        requested = %requested,
        capped = %capped,
        correlation_cut_applied,
        "sizing: decision"
    );

    Ok(SizeDecision {
        mint,
        base_fraction,
        compounding_multiplier: multiplier,
        correlation_cut_applied,
        requested_usd_micros: requested,
        capped_usd_micros: capped,
        capped_lamports,
        explanation,
        decided_at: Utc::now(),
    })
}

fn scale_usd(usd_micros: UsdMicros, multiplier: f64) -> SizingResult<UsdMicros> {
    if !multiplier.is_finite() || multiplier < 0.0 {
        return Err(SizingError::invalid(
            "multiplier",
            "must be finite and non-negative",
        ));
    }
    let scaled = usd_micros.0 as f64 * multiplier;
    if !scaled.is_finite() || scaled > i64::MAX as f64 || scaled < i64::MIN as f64 {
        return Err(SizingError::overflow("scale_usd"));
    }
    Ok(UsdMicros(scaled.round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fraction_outside_zero_to_one_is_rejected() {
        assert!(Fraction::new(1.5).is_err());
        assert!(Fraction::new(-0.1).is_err());
        assert!(Fraction::new(f64::NAN).is_err());
    }

    #[test]
    fn a_fraction_of_non_positive_equity_is_always_zero_not_an_error() {
        let half = Fraction::new(0.5).unwrap();
        assert_eq!(half.of(UsdMicros::ZERO).unwrap(), UsdMicros::ZERO);
        assert_eq!(half.of(UsdMicros(-100)).unwrap(), UsdMicros::ZERO);
    }

    #[test]
    fn a_fraction_of_positive_equity_scales_correctly() {
        let quarter = Fraction::new(0.25).unwrap();
        let equity = UsdMicros::from_usd(1_000.0).unwrap();
        assert_eq!(
            quarter.of(equity).unwrap(),
            UsdMicros::from_usd(250.0).unwrap()
        );
    }

    #[test]
    fn scale_usd_rejects_a_negative_multiplier() {
        assert!(scale_usd(UsdMicros::from_usd(100.0).unwrap(), -1.0).is_err());
    }

    #[test]
    fn scale_usd_is_identity_at_one() {
        let usd = UsdMicros::from_usd(42.0).unwrap();
        assert_eq!(scale_usd(usd, 1.0).unwrap(), usd);
    }
}
