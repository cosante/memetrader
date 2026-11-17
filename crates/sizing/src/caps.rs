//! Apply owner caps last. Per `DECISIONS.md` item 9 ("Risk caps
//! remain, but they are permissive owner-configurable settings, not
//! architecture gates"), nothing in this module enforces a ceiling
//! other than reading `policy::Caps` as the owner currently has it
//! set — there is no hardcoded ceiling anywhere in this crate. A cap
//! only ever shrinks a request down to whatever the owner has
//! currently configured; it never raises one, and it never refuses a
//! cap the owner raised.

use types::{Lamports, UsdMicros};

use crate::error::{SizingError, SizingResult};
use crate::SizingPolicy;

/// Converts `policy.caps.max_lamports_per_trade` (lamports-native)
/// into this crate's USD-native unit, using the caller-supplied
/// `sol_usd_price_usd_micros` — never a hardcoded or assumed price.
/// A stale or zero price is a caller bug this function refuses to
/// paper over.
pub fn max_notional_usd_micros(policy: &SizingPolicy) -> SizingResult<UsdMicros> {
    if policy.sol_usd_price_usd_micros.0 <= 0 {
        return Err(SizingError::invalid(
            "sol_usd_price_usd_micros",
            "must be a real, positive SOL/USD price",
        ));
    }
    let sol = policy.caps.max_lamports_per_trade.as_sol();
    Ok(UsdMicros::from_usd(
        sol * policy.sol_usd_price_usd_micros.as_usd(),
    )?)
}

/// Converts a USD-native notional into the lamports this crate's
/// caller would actually have to spend, at `sol_usd_price_usd_micros`.
pub fn usd_to_lamports(
    usd_micros: UsdMicros,
    sol_usd_price_usd_micros: UsdMicros,
) -> SizingResult<Lamports> {
    if sol_usd_price_usd_micros.0 <= 0 {
        return Err(SizingError::invalid(
            "sol_usd_price_usd_micros",
            "must be a real, positive SOL/USD price",
        ));
    }
    if usd_micros.0 < 0 {
        return Err(SizingError::invalid(
            "usd_micros",
            "cannot convert a negative notional to lamports",
        ));
    }
    let sol = usd_micros.as_usd() / sol_usd_price_usd_micros.as_usd();
    Ok(Lamports::from_sol(sol)?)
}

/// Applies the owner's absolute per-trade cap and open-position cap
/// last: zero if the owner's `max_open_positions` is already reached,
/// otherwise clamps `requested` to the smaller of current equity and
/// the lamports cap converted to USD.
pub fn apply_caps(
    requested: UsdMicros,
    equity_usd_micros: UsdMicros,
    open_positions_count: usize,
    policy: &SizingPolicy,
) -> SizingResult<UsdMicros> {
    if requested.0 < 0 {
        return Err(SizingError::invalid(
            "requested_usd_micros",
            "a sizing request cannot be negative",
        ));
    }
    let open_positions_count = u32::try_from(open_positions_count).unwrap_or(u32::MAX);
    if !policy.caps.permits_open_positions(open_positions_count) {
        return Ok(UsdMicros::ZERO);
    }

    let cap_from_lamports = max_notional_usd_micros(policy)?;
    let mut ceiling = cap_from_lamports;
    if equity_usd_micros.0 < ceiling.0 {
        ceiling = equity_usd_micros;
    }
    if ceiling.0 < 0 {
        ceiling = UsdMicros::ZERO;
    }

    Ok(if requested.0 > ceiling.0 {
        ceiling
    } else {
        requested
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use policy::Caps;

    fn policy_with(caps: Caps, sol_usd_price: f64) -> SizingPolicy {
        SizingPolicy {
            caps,
            sol_usd_price_usd_micros: UsdMicros::from_usd(sol_usd_price).unwrap(),
        }
    }

    #[test]
    fn max_notional_converts_the_lamports_cap_at_the_given_price() {
        let mut caps = Caps::conservative_default();
        caps.max_lamports_per_trade = Lamports::from_sol(1.0).unwrap();
        let policy = policy_with(caps, 200.0);
        assert_eq!(
            max_notional_usd_micros(&policy).unwrap(),
            UsdMicros::from_usd(200.0).unwrap()
        );
    }

    #[test]
    fn max_notional_rejects_a_non_positive_price() {
        let policy = SizingPolicy {
            caps: Caps::conservative_default(),
            sol_usd_price_usd_micros: UsdMicros::ZERO,
        };
        assert!(max_notional_usd_micros(&policy).is_err());
    }

    #[test]
    fn apply_caps_clamps_a_request_above_the_lamports_cap() {
        let mut caps = Caps::conservative_default();
        caps.max_lamports_per_trade = Lamports::from_sol(1.0).unwrap();
        caps.max_open_positions = 10;
        let policy = policy_with(caps, 200.0);

        let requested = UsdMicros::from_usd(10_000.0).unwrap();
        let equity = UsdMicros::from_usd(50_000.0).unwrap();
        let capped = apply_caps(requested, equity, 0, &policy).unwrap();
        assert_eq!(capped, UsdMicros::from_usd(200.0).unwrap());
    }

    #[test]
    fn apply_caps_never_raises_a_request_above_what_was_asked() {
        let mut caps = Caps::conservative_default();
        caps.max_lamports_per_trade = Lamports::from_sol(1_000.0).unwrap();
        caps.max_open_positions = 10;
        let policy = policy_with(caps, 200.0);

        let requested = UsdMicros::from_usd(10.0).unwrap();
        let equity = UsdMicros::from_usd(50_000.0).unwrap();
        let capped = apply_caps(requested, equity, 0, &policy).unwrap();
        assert_eq!(capped, requested);
    }

    #[test]
    fn apply_caps_zeroes_out_once_the_open_position_cap_is_reached() {
        let mut caps = Caps::conservative_default();
        caps.max_open_positions = 3;
        let policy = policy_with(caps, 200.0);

        let requested = UsdMicros::from_usd(1.0).unwrap();
        let equity = UsdMicros::from_usd(1_000.0).unwrap();
        let capped = apply_caps(requested, equity, 3, &policy).unwrap();
        assert_eq!(capped, UsdMicros::ZERO);
    }

    #[test]
    fn apply_caps_is_also_bounded_by_equity_not_only_the_owner_cap() {
        let mut caps = Caps::conservative_default();
        caps.max_lamports_per_trade = Lamports::from_sol(1_000.0).unwrap();
        caps.max_open_positions = 10;
        let policy = policy_with(caps, 200.0);

        let requested = UsdMicros::from_usd(500.0).unwrap();
        let equity = UsdMicros::from_usd(100.0).unwrap();
        let capped = apply_caps(requested, equity, 0, &policy).unwrap();
        assert_eq!(capped, equity);
    }
}
