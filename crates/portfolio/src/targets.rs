//! Optional target allocations the sizer can read. This crate never
//! sets a target itself (no strategy/alpha logic lives here) — it only
//! validates and holds whatever target set a caller (eventually
//! `sizing`/`strategy`) has already decided on, so `sizing` has one
//! well-typed place to read "how much of the book should this mint be"
//! from instead of each crate inventing its own shape.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::Mint;

use crate::error::{PortfolioError, PortfolioResult};

/// One mint's target share of total equity, as a fraction in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Allocation {
    pub mint: Mint,
    pub target_fraction: f64,
}

impl Allocation {
    pub fn new(mint: Mint, target_fraction: f64) -> PortfolioResult<Self> {
        if !target_fraction.is_finite() || !(0.0..=1.0).contains(&target_fraction) {
            return Err(PortfolioError::invalid(
                "target_fraction",
                "must be finite and within [0, 1]",
            ));
        }
        Ok(Self {
            mint,
            target_fraction,
        })
    }
}

/// A full target-allocation set, validated as a whole (fractions must
/// not sum past 1.0 — the remainder is implicitly cash) and timestamped
/// so a stale target set can be told apart from a fresh one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetAllocations {
    pub allocations: Vec<Allocation>,
    pub updated_at: DateTime<Utc>,
}

impl TargetAllocations {
    /// Builds a validated target set: every fraction already in
    /// `[0, 1]` (each [`Allocation`] enforces that on construction),
    /// no duplicate mint, and the fractions summing to at most 1.0 —
    /// a sizer reading more than 100% of equity committed across
    /// targets would be reading a broken set, not an aggressive one.
    pub fn new(allocations: Vec<Allocation>, updated_at: DateTime<Utc>) -> PortfolioResult<Self> {
        let mut seen = std::collections::HashSet::new();
        let mut total = 0.0_f64;
        for allocation in &allocations {
            if !seen.insert(allocation.mint) {
                return Err(PortfolioError::invalid(
                    "allocations",
                    format!("duplicate target for mint {}", allocation.mint),
                ));
            }
            total += allocation.target_fraction;
        }
        if total > 1.0 + 1e-9 {
            return Err(PortfolioError::invalid(
                "allocations",
                format!("target fractions sum to {total:.6}, exceeding 1.0"),
            ));
        }
        Ok(Self {
            allocations,
            updated_at,
        })
    }

    pub fn target_for(&self, mint: Mint) -> Option<f64> {
        self.allocations
            .iter()
            .find(|a| a.mint == mint)
            .map(|a| a.target_fraction)
    }

    /// What is left unallocated to any specific mint (implicitly cash
    /// or "sizer's discretion", never silently assumed to be zero).
    pub fn unallocated_fraction(&self) -> f64 {
        1.0 - self
            .allocations
            .iter()
            .map(|a| a.target_fraction)
            .sum::<f64>()
    }
}

#[cfg(test)]
mod tests {
    use solana_sdk::pubkey::Pubkey;

    use super::*;

    fn mint() -> Mint {
        Mint::legacy(Pubkey::new_unique())
    }

    #[test]
    fn a_fraction_outside_zero_to_one_is_rejected() {
        assert!(Allocation::new(mint(), 1.5).is_err());
        assert!(Allocation::new(mint(), -0.1).is_err());
    }

    #[test]
    fn fractions_summing_to_exactly_one_are_accepted() {
        let a = Allocation::new(mint(), 0.6).unwrap();
        let b = Allocation::new(mint(), 0.4).unwrap();
        let targets = TargetAllocations::new(vec![a, b], Utc::now()).unwrap();
        assert!((targets.unallocated_fraction()).abs() < 1e-9);
    }

    #[test]
    fn fractions_summing_past_one_are_rejected() {
        let a = Allocation::new(mint(), 0.7).unwrap();
        let b = Allocation::new(mint(), 0.7).unwrap();
        assert!(TargetAllocations::new(vec![a, b], Utc::now()).is_err());
    }

    #[test]
    fn a_duplicate_mint_target_is_rejected() {
        let m = mint();
        let a = Allocation::new(m, 0.2).unwrap();
        let b = Allocation::new(m, 0.3).unwrap();
        assert!(TargetAllocations::new(vec![a, b], Utc::now()).is_err());
    }

    #[test]
    fn target_for_an_unlisted_mint_is_none() {
        let a = Allocation::new(mint(), 0.5).unwrap();
        let targets = TargetAllocations::new(vec![a], Utc::now()).unwrap();
        assert_eq!(targets.target_for(mint()), None);
    }
}
