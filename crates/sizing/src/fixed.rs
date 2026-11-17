//! Fixed notional or fixed-fraction of equity. The simplest [`Sizer`]
//! this crate ships: no edge estimate, no Kelly math — either a flat
//! USD amount every time, or a flat fraction of whatever equity
//! currently is.

use types::{Mint, ScoredSignal, UsdMicros};

use crate::compound::ProfitLockedCompounding;
use crate::correlation::CorrelationGuard;
use crate::error::SizingResult;
use crate::{
    run_pipeline, Book, CompoundingRule, CompoundingState, Fraction, SizeDecision, Sizer,
    SizingPolicy,
};

/// Which flat rule [`FixedSizer`] applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FixedBasis {
    /// A flat USD notional, regardless of current equity. Internally
    /// converted to an equity fraction (clamped to `[0, 1]`) so it can
    /// share [`crate::run_pipeline`] with every other basis.
    Notional(UsdMicros),
    /// A fixed fraction of current equity, every time.
    FractionOfEquity(Fraction),
}

pub struct FixedSizer {
    basis: FixedBasis,
    compounding_state: CompoundingState,
    correlation: Option<CorrelationGuard>,
    compounding_rule: Box<dyn CompoundingRule>,
}

impl FixedSizer {
    pub fn notional(amount_usd_micros: UsdMicros, compounding_state: CompoundingState) -> Self {
        Self::with_basis(FixedBasis::Notional(amount_usd_micros), compounding_state)
    }

    pub fn fraction_of_equity(fraction: Fraction, compounding_state: CompoundingState) -> Self {
        Self::with_basis(FixedBasis::FractionOfEquity(fraction), compounding_state)
    }

    fn with_basis(basis: FixedBasis, compounding_state: CompoundingState) -> Self {
        Self {
            basis,
            compounding_state,
            correlation: None,
            compounding_rule: Box::new(ProfitLockedCompounding),
        }
    }

    pub fn with_correlation_guard(mut self, guard: CorrelationGuard) -> Self {
        self.correlation = Some(guard);
        self
    }

    fn base_fraction(&self, equity_usd_micros: UsdMicros) -> SizingResult<Fraction> {
        match self.basis {
            FixedBasis::FractionOfEquity(fraction) => Ok(fraction),
            FixedBasis::Notional(amount) => {
                if equity_usd_micros.0 <= 0 {
                    return Ok(Fraction::ZERO);
                }
                let raw = amount.as_usd() / equity_usd_micros.as_usd();
                Fraction::new(raw.clamp(0.0, 1.0))
            }
        }
    }

    fn size_for_mint(
        &self,
        mint: Mint,
        book: &Book<'_>,
        policy: &SizingPolicy,
    ) -> SizingResult<SizeDecision> {
        let equity = book.portfolio.equity()?.total_usd_micros()?;
        let base_fraction = self.base_fraction(equity)?;
        run_pipeline(
            mint,
            equity,
            base_fraction,
            None,
            self.compounding_rule.as_ref(),
            &self.compounding_state,
            self.correlation.as_ref(),
            book,
            policy,
        )
    }
}

impl Sizer for FixedSizer {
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

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn a_fraction_of_equity_basis_ignores_equity_and_returns_itself() {
        let sizer = FixedSizer::fraction_of_equity(
            Fraction::new(0.1).unwrap(),
            CompoundingState::disabled(UsdMicros::ZERO),
        );
        assert_eq!(sizer.base_fraction(usd(10_000.0)).unwrap().value(), 0.1);
        assert_eq!(sizer.base_fraction(usd(1.0)).unwrap().value(), 0.1);
    }

    #[test]
    fn a_notional_basis_converts_to_the_matching_fraction_of_equity() {
        let sizer = FixedSizer::notional(usd(100.0), CompoundingState::disabled(UsdMicros::ZERO));
        let fraction = sizer.base_fraction(usd(1_000.0)).unwrap();
        assert!((fraction.value() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_notional_basis_clamps_to_one_when_it_exceeds_equity() {
        let sizer =
            FixedSizer::notional(usd(10_000.0), CompoundingState::disabled(UsdMicros::ZERO));
        let fraction = sizer.base_fraction(usd(1_000.0)).unwrap();
        assert_eq!(fraction.value(), 1.0);
    }

    #[test]
    fn a_notional_basis_against_zero_equity_is_zero_not_a_division_error() {
        let sizer = FixedSizer::notional(usd(100.0), CompoundingState::disabled(UsdMicros::ZERO));
        let fraction = sizer.base_fraction(UsdMicros::ZERO).unwrap();
        assert_eq!(fraction, Fraction::ZERO);
    }
}
