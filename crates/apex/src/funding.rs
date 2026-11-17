//! Hourly funding accounting into P&L. ApeX Omni perps pay/charge
//! funding on a fixed schedule (hourly, per [`crate::ApexFunding`]);
//! this module turns one funding event into a realized P&L delta a
//! caller folds into `positions::PositionPnl` the same way a trading
//! fee already is — funding is economically a fee, just one that can
//! be negative (the position holder receives it) depending on sign and
//! side.
//!
//! This module performs no I/O and holds no key: it is pure arithmetic
//! over caller-supplied values, same convention `positions::pnl`
//! itself already uses.

use types::{Side, UsdMicros};

use crate::error::{ApexError, ApexResult};

/// Computes one hourly funding charge for a position of `side` and
/// `size_contracts`, at `mark_price_usd_micros`, given the venue's
/// published `funding_rate` for that hour.
///
/// ApeX Omni's own convention (same as most perp venues): a positive
/// `funding_rate` means longs pay shorts; a negative rate means shorts
/// pay longs. `amount = notional * funding_rate`, sign-adjusted so a
/// long position's charge is `notional * funding_rate` directly (paid
/// when positive) and a short position's charge is the negation of
/// that (a short is paid when longs are paying).
pub fn hourly_funding_charge(
    side: Side,
    size_contracts: u64,
    mark_price_usd_micros: UsdMicros,
    funding_rate: f64,
) -> ApexResult<UsdMicros> {
    if !funding_rate.is_finite() {
        return Err(ApexError::InvalidOrder(
            "funding_rate must be finite".to_string(),
        ));
    }
    let notional = (size_contracts as i128)
        .checked_mul(mark_price_usd_micros.0 as i128)
        .ok_or_else(|| ApexError::InvalidOrder("funding notional overflowed".to_string()))?;
    let raw = notional as f64 * funding_rate;
    let signed = if side.is_increasing() { raw } else { -raw };
    if signed > i64::MAX as f64 || signed < i64::MIN as f64 {
        return Err(ApexError::InvalidOrder(
            "funding charge overflowed i64 micros".to_string(),
        ));
    }
    Ok(UsdMicros(signed.round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn a_long_pays_funding_when_the_rate_is_positive() {
        let charge = hourly_funding_charge(Side::Long, 10, usd(100.0), 0.0001).unwrap();
        // notional = 1000, rate = 0.0001 -> 0.1
        assert_eq!(charge, usd(0.1));
    }

    #[test]
    fn a_short_receives_funding_when_the_rate_is_positive() {
        let charge = hourly_funding_charge(Side::Short, 10, usd(100.0), 0.0001).unwrap();
        assert_eq!(charge, usd(-0.1));
    }

    #[test]
    fn a_negative_rate_flips_who_pays() {
        let long_charge = hourly_funding_charge(Side::Long, 10, usd(100.0), -0.0001).unwrap();
        assert_eq!(long_charge, usd(-0.1));
    }

    #[test]
    fn a_non_finite_rate_is_rejected() {
        assert!(hourly_funding_charge(Side::Long, 10, usd(100.0), f64::NAN).is_err());
    }
}
