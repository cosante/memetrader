//! Optional cut if too much of the book is already the same mint.
//! `Sizer` impls carry this as an `Option<CorrelationGuard>` — it is
//! genuinely optional, per the file-tree's own "Optional cut" wording,
//! never wired in unconditionally.
//!
//! Scoped to one mint at a time (matching what `portfolio::Exposure`
//! actually reports per-mint); a wider "same factor/mint family"
//! grouping (e.g. every mint from one launcher) would need a family
//! classifier this crate has no dependency to build honestly — not
//! added here as a guess.

use portfolio::Exposure;
use types::{Mint, UsdMicros};

use crate::error::{SizingError, SizingResult};
use crate::Fraction;

/// Caps how much of total equity may sit in gross exposure to one
/// mint. `remaining_room_usd_micros` reports what is left before that
/// cap, never more — a mint already at or past the cap reports zero
/// room, not a negative number clamped silently elsewhere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorrelationGuard {
    pub max_same_mint_fraction: Fraction,
}

impl CorrelationGuard {
    pub fn new(max_same_mint_fraction: Fraction) -> Self {
        Self {
            max_same_mint_fraction,
        }
    }

    /// How much more USD notional this mint can take before its gross
    /// exposure reaches `max_same_mint_fraction` of `equity_usd_micros`.
    pub fn remaining_room_usd_micros(
        &self,
        mint: Mint,
        exposure: &Exposure,
        equity_usd_micros: UsdMicros,
    ) -> SizingResult<UsdMicros> {
        let cap = self.max_same_mint_fraction.of(equity_usd_micros)?;
        let current = exposure
            .by_mint
            .iter()
            .find(|m| m.mint == mint)
            .map(|m| m.gross_usd_micros)
            .unwrap_or(UsdMicros::ZERO);
        if current.0 >= cap.0 {
            return Ok(UsdMicros::ZERO);
        }
        (cap - current).map_err(|_| SizingError::overflow("correlation_remaining_room"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;

    fn mint() -> Mint {
        Mint::legacy(Pubkey::new_unique())
    }

    fn exposure_with(mint: Mint, gross_usd: f64) -> Exposure {
        Exposure {
            by_venue: vec![],
            by_mint: vec![portfolio::MintExposure {
                mint,
                gross_usd_micros: UsdMicros::from_usd(gross_usd).unwrap(),
                net_usd_micros: UsdMicros::from_usd(gross_usd).unwrap(),
            }],
            total_gross_usd_micros: UsdMicros::from_usd(gross_usd).unwrap(),
            total_net_usd_micros: UsdMicros::from_usd(gross_usd).unwrap(),
        }
    }

    #[test]
    fn a_mint_with_no_existing_exposure_has_the_full_cap_as_room() {
        let guard = CorrelationGuard::new(Fraction::new(0.2).unwrap());
        let empty = Exposure {
            by_venue: vec![],
            by_mint: vec![],
            total_gross_usd_micros: UsdMicros::ZERO,
            total_net_usd_micros: UsdMicros::ZERO,
        };
        let room = guard
            .remaining_room_usd_micros(mint(), &empty, UsdMicros::from_usd(1_000.0).unwrap())
            .unwrap();
        assert_eq!(room, UsdMicros::from_usd(200.0).unwrap());
    }

    #[test]
    fn a_mint_already_past_the_cap_has_zero_room() {
        let m = mint();
        let guard = CorrelationGuard::new(Fraction::new(0.2).unwrap());
        let exposure = exposure_with(m, 300.0);
        let room = guard
            .remaining_room_usd_micros(m, &exposure, UsdMicros::from_usd(1_000.0).unwrap())
            .unwrap();
        assert_eq!(room, UsdMicros::ZERO);
    }

    #[test]
    fn a_mint_partially_into_the_cap_reports_the_exact_remainder() {
        let m = mint();
        let guard = CorrelationGuard::new(Fraction::new(0.2).unwrap());
        let exposure = exposure_with(m, 150.0);
        let room = guard
            .remaining_room_usd_micros(m, &exposure, UsdMicros::from_usd(1_000.0).unwrap())
            .unwrap();
        assert_eq!(room, UsdMicros::from_usd(50.0).unwrap());
    }

    #[test]
    fn a_different_mints_exposure_never_shrinks_this_mints_room() {
        let guard = CorrelationGuard::new(Fraction::new(0.2).unwrap());
        let exposure = exposure_with(mint(), 900.0);
        let room = guard
            .remaining_room_usd_micros(mint(), &exposure, UsdMicros::from_usd(1_000.0).unwrap())
            .unwrap();
        assert_eq!(room, UsdMicros::from_usd(200.0).unwrap());
    }
}
