//! Fractional Kelly from a declared edge and win rate; never
//! uncapped. [`KellyEstimate`] carries a strategy's own declared edge
//! (never derived from a bare `types::ScoredSignal::score` inside
//! this crate, which would be guessing an edge this crate has no
//! basis to invent). [`KellySizer`] refuses, at construction, any
//! configured fraction above [`MAX_ALLOWED_KELLY_FRACTION`] — full
//! Kelly (a fraction of `1.0`) is structurally unreachable through
//! this type, not just discouraged by convention.

use serde::{Deserialize, Serialize};
use statrs::distribution::{ContinuousCDF, Normal};

use types::{Mint, ScoredSignal};

use crate::compound::ProfitLockedCompounding;
use crate::correlation::CorrelationGuard;
use crate::error::{SizingError, SizingResult};
use crate::{
    run_pipeline, Book, CompoundingRule, CompoundingState, Fraction, SizeDecision, Sizer,
    SizingPolicy,
};

/// The hard ceiling this crate enforces on any configured Kelly
/// fraction: half-Kelly is the most aggressive fractional-Kelly
/// setting this crate will ever apply, regardless of what an owner
/// configures [`KellySizer`] with. Full Kelly is refused at
/// construction time (see `tests/kelly_fraction.rs`).
pub const MAX_ALLOWED_KELLY_FRACTION: f64 = 0.5;

/// A strategy's own declared edge: a win rate and a reward:risk payoff
/// ratio, both backed by the strategy's own backtest/track record.
/// Optionally carries `sample_size` so [`Self::edge_confidence`] can
/// shrink an under-sampled declared edge instead of trusting it at
/// face value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KellyEstimate {
    /// Probability of a winning trade, in `[0, 1]`.
    pub win_rate: f64,
    /// Reward:risk ratio ("b" in the classic Kelly formula): units
    /// won per unit risked on a winning trade. Must be strictly
    /// positive.
    pub payoff_ratio: f64,
    /// How many trades this `win_rate` was observed over, if known.
    /// `None` means "take the declared win rate as fully trusted" —
    /// [`Self::edge_confidence`] then returns `1.0`.
    pub sample_size: Option<u32>,
}

impl KellyEstimate {
    pub fn new(win_rate: f64, payoff_ratio: f64) -> SizingResult<Self> {
        if !win_rate.is_finite() || !(0.0..=1.0).contains(&win_rate) {
            return Err(SizingError::invalid(
                "win_rate",
                "must be finite and within [0, 1]",
            ));
        }
        if !payoff_ratio.is_finite() || payoff_ratio <= 0.0 {
            return Err(SizingError::invalid(
                "payoff_ratio",
                "must be finite and positive",
            ));
        }
        Ok(Self {
            win_rate,
            payoff_ratio,
            sample_size: None,
        })
    }

    pub fn with_sample_size(mut self, sample_size: u32) -> Self {
        self.sample_size = Some(sample_size);
        self
    }

    /// The full (unconstrained) Kelly fraction: `p - q/b`. Clamped at
    /// zero on the low end — a negative edge means "do not bet",
    /// never a negative/short position this crate would invent on
    /// its own. Not clamped on the high end here; [`KellySizer`]'s
    /// own configured fraction (itself ceilinged at
    /// [`MAX_ALLOWED_KELLY_FRACTION`]) is what keeps the *applied*
    /// size away from full Kelly, not this raw number.
    pub fn full_kelly_fraction(&self) -> f64 {
        let loss_rate = 1.0 - self.win_rate;
        let raw = self.win_rate - (loss_rate / self.payoff_ratio);
        raw.max(0.0)
    }

    /// A one-sided normal-approximation confidence, in `[0, 1]`, that
    /// the true win rate is really above 50% given `sample_size`
    /// observations of `win_rate`. A thin sample (or no sample size
    /// declared at all, i.e. `1.0`) never *raises* the applied
    /// fraction above what [`Self::full_kelly_fraction`] already
    /// says — this only ever shrinks it further.
    pub fn edge_confidence(&self) -> SizingResult<f64> {
        let Some(n) = self.sample_size else {
            return Ok(1.0);
        };
        if n == 0 {
            return Ok(0.0);
        }
        let n = f64::from(n);
        let p = self.win_rate;
        let standard_error = (p * (1.0 - p) / n).sqrt();
        if standard_error <= 0.0 {
            // A win rate of exactly 0.0 or 1.0 has zero variance; the
            // sample itself is the whole story, no approximation
            // needed to be confident either way.
            return Ok(1.0);
        }
        let z = (p - 0.5) / standard_error;
        let normal = Normal::new(0.0, 1.0)
            .map_err(|e| SizingError::invalid("sample_size", e.to_string()))?;
        Ok(normal.cdf(z).clamp(0.0, 1.0))
    }
}

/// Sizes by a configured fraction of the strategy's own full-Kelly
/// edge, discounted further by [`KellyEstimate::edge_confidence`].
pub struct KellySizer {
    estimate: KellyEstimate,
    configured_fraction: Fraction,
    compounding_state: CompoundingState,
    correlation: Option<CorrelationGuard>,
    compounding_rule: Box<dyn CompoundingRule>,
}

impl KellySizer {
    /// Refuses construction if `configured_fraction` exceeds
    /// [`MAX_ALLOWED_KELLY_FRACTION`] — full Kelly can never be
    /// configured, not even once.
    pub fn new(
        estimate: KellyEstimate,
        configured_fraction: Fraction,
        compounding_state: CompoundingState,
    ) -> SizingResult<Self> {
        if configured_fraction.value() > MAX_ALLOWED_KELLY_FRACTION {
            return Err(SizingError::FullKellyRefused {
                configured: configured_fraction.value(),
                ceiling: MAX_ALLOWED_KELLY_FRACTION,
            });
        }
        Ok(Self {
            estimate,
            configured_fraction,
            compounding_state,
            correlation: None,
            compounding_rule: Box::new(ProfitLockedCompounding),
        })
    }

    pub fn with_correlation_guard(mut self, guard: CorrelationGuard) -> Self {
        self.correlation = Some(guard);
        self
    }

    fn base_fraction(&self) -> SizingResult<Fraction> {
        let full = self.estimate.full_kelly_fraction();
        let confidence = self.estimate.edge_confidence()?;
        Fraction::new((full * self.configured_fraction.value() * confidence).clamp(0.0, 1.0))
    }

    fn size_for_mint(
        &self,
        mint: Mint,
        book: &Book<'_>,
        policy: &SizingPolicy,
    ) -> SizingResult<SizeDecision> {
        let equity = book.portfolio.equity()?.total_usd_micros()?;
        let base_fraction = self.base_fraction()?;
        run_pipeline(
            mint,
            equity,
            base_fraction,
            Some(&self.estimate),
            self.compounding_rule.as_ref(),
            &self.compounding_state,
            self.correlation.as_ref(),
            book,
            policy,
        )
    }
}

impl Sizer for KellySizer {
    fn size(
        &self,
        signal: &ScoredSignal,
        book: &Book<'_>,
        policy: &SizingPolicy,
    ) -> SizingResult<SizeDecision> {
        self.size_for_mint(signal.mint, book, policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::UsdMicros;

    #[test]
    fn a_negative_edge_full_kelly_fraction_is_clamped_to_zero() {
        // Win rate 0.4, payoff 1.0: 0.4 - 0.6/1.0 = -0.2 raw -> 0.0.
        let estimate = KellyEstimate::new(0.4, 1.0).unwrap();
        assert_eq!(estimate.full_kelly_fraction(), 0.0);
    }

    #[test]
    fn a_real_edge_full_kelly_fraction_matches_the_classic_formula() {
        // Win rate 0.6, payoff 2.0: 0.6 - 0.4/2.0 = 0.4.
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        assert!((estimate.full_kelly_fraction() - 0.4).abs() < 1e-9);
    }

    #[test]
    fn invalid_win_rate_or_payoff_ratio_is_rejected() {
        assert!(KellyEstimate::new(1.5, 1.0).is_err());
        assert!(KellyEstimate::new(0.5, 0.0).is_err());
        assert!(KellyEstimate::new(0.5, -1.0).is_err());
    }

    #[test]
    fn no_declared_sample_size_means_full_confidence() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        assert_eq!(estimate.edge_confidence().unwrap(), 1.0);
    }

    #[test]
    fn a_tiny_sample_size_at_a_coin_flip_win_rate_is_low_confidence() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap().with_sample_size(5);
        let confidence = estimate.edge_confidence().unwrap();
        assert!(confidence < 0.9, "confidence was {confidence}");
    }

    #[test]
    fn a_large_sample_size_at_the_same_win_rate_is_high_confidence() {
        let estimate = KellyEstimate::new(0.6, 2.0)
            .unwrap()
            .with_sample_size(5_000);
        let confidence = estimate.edge_confidence().unwrap();
        assert!(confidence > 0.99, "confidence was {confidence}");
    }

    #[test]
    fn constructing_a_kelly_sizer_at_full_kelly_is_refused() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        let result = KellySizer::new(
            estimate,
            Fraction::new(1.0).unwrap(),
            CompoundingState::disabled(UsdMicros::ZERO),
        );
        assert!(matches!(result, Err(SizingError::FullKellyRefused { .. })));
    }

    #[test]
    fn constructing_a_kelly_sizer_above_the_ceiling_but_under_one_is_also_refused() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        let result = KellySizer::new(
            estimate,
            Fraction::new(0.75).unwrap(),
            CompoundingState::disabled(UsdMicros::ZERO),
        );
        assert!(matches!(result, Err(SizingError::FullKellyRefused { .. })));
    }

    #[test]
    fn a_fraction_at_or_under_the_ceiling_constructs_successfully() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        assert!(KellySizer::new(
            estimate,
            Fraction::new(MAX_ALLOWED_KELLY_FRACTION).unwrap(),
            CompoundingState::disabled(UsdMicros::ZERO),
        )
        .is_ok());
    }
}
