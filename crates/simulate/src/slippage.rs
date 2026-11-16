//! Expected-vs-realized slippage, where "realized" comes from an actual
//! decoded trade event found in the simulated transaction's own logs
//! (`decode::PumpTradeEvent`/`decode::JupiterSwapEvent`), not a guess —
//! see `src/honeypot.rs` and `src/lib.rs` for where that event is pulled
//! out of `rpc::SimResult::logs` before this module ever runs.

use serde::{Deserialize, Serialize};

/// One request's slippage picture: what the caller expected, the
/// worst-case floor implied by their own `max_slippage_bps`, and (when a
/// trade event was actually found in the simulated logs) what the
/// simulation itself realized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlippageReport {
    pub expected_amount: u64,
    pub worst_case_amount: u64,
    pub realized_amount: Option<u64>,
    /// Shortfall in basis points: positive means the realized amount came
    /// in below `expected_amount` by that many bps of `expected_amount`;
    /// negative means it came in above (a better fill). `None` only when
    /// `expected_amount` is zero (shortfall is undefined, not infinite).
    pub realized_shortfall_bps: Option<i64>,
    /// True when no realized amount contradicts the caller's own
    /// `max_slippage_bps` tolerance. Stays `true` when `realized_amount`
    /// is `None` — this module cannot flag a shortfall it never observed,
    /// so a caller that treats "no trade event found" itself as unsafe
    /// must check `realized_amount.is_none()` directly, not rely on this
    /// flag.
    pub within_tolerance: bool,
}

/// `expected_amount * (10_000 - max_slippage_bps) / 10_000`, computed in
/// `u128` so a large token amount times a near-10_000 bps spread never
/// overflows `u64` math before the final divide.
pub fn worst_case_amount(expected_amount: u64, max_slippage_bps: u32) -> u64 {
    let bps = max_slippage_bps.min(10_000) as u128;
    let factor = 10_000u128 - bps;
    ((expected_amount as u128 * factor) / 10_000u128) as u64
}

/// Builds the full [`SlippageReport`] for one request.
pub fn evaluate(
    expected_amount: u64,
    max_slippage_bps: u32,
    realized_amount: Option<u64>,
) -> SlippageReport {
    let worst_case = worst_case_amount(expected_amount, max_slippage_bps);

    if expected_amount == 0 {
        return SlippageReport {
            expected_amount,
            worst_case_amount: worst_case,
            realized_amount,
            realized_shortfall_bps: None,
            within_tolerance: true,
        };
    }

    let shortfall_bps = realized_amount.map(|realized| {
        let expected = expected_amount as i128;
        let realized = realized as i128;
        ((expected - realized) * 10_000 / expected) as i64
    });

    let within_tolerance = match shortfall_bps {
        Some(bps) => bps <= max_slippage_bps as i64,
        None => true,
    };

    SlippageReport {
        expected_amount,
        worst_case_amount: worst_case,
        realized_amount,
        realized_shortfall_bps: shortfall_bps,
        within_tolerance,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_case_at_zero_bps_equals_expected() {
        assert_eq!(worst_case_amount(1_000_000, 0), 1_000_000);
    }

    #[test]
    fn worst_case_at_100_bps_is_one_percent_lower() {
        assert_eq!(worst_case_amount(1_000_000, 100), 990_000);
    }

    #[test]
    fn worst_case_clamps_bps_above_10_000() {
        assert_eq!(worst_case_amount(1_000_000, 50_000), 0);
    }

    #[test]
    fn a_realized_amount_matching_expected_is_zero_shortfall_and_in_tolerance() {
        let report = evaluate(1_000_000, 100, Some(1_000_000));
        assert_eq!(report.realized_shortfall_bps, Some(0));
        assert!(report.within_tolerance);
    }

    #[test]
    fn a_realized_shortfall_within_the_allowed_bps_stays_in_tolerance() {
        // 50 bps shortfall, allowed up to 100.
        let report = evaluate(1_000_000, 100, Some(995_000));
        assert_eq!(report.realized_shortfall_bps, Some(50));
        assert!(report.within_tolerance);
    }

    #[test]
    fn a_realized_shortfall_beyond_the_allowed_bps_fails_tolerance() {
        // 500 bps shortfall, allowed up to 100.
        let report = evaluate(1_000_000, 100, Some(950_000));
        assert_eq!(report.realized_shortfall_bps, Some(500));
        assert!(!report.within_tolerance);
    }

    #[test]
    fn a_better_than_expected_fill_is_a_negative_shortfall_and_in_tolerance() {
        let report = evaluate(1_000_000, 100, Some(1_010_000));
        assert_eq!(report.realized_shortfall_bps, Some(-100));
        assert!(report.within_tolerance);
    }

    #[test]
    fn no_realized_amount_stays_in_tolerance_by_default() {
        let report = evaluate(1_000_000, 100, None);
        assert!(report.realized_amount.is_none());
        assert!(report.within_tolerance);
    }

    #[test]
    fn a_zero_expected_amount_leaves_shortfall_undefined_not_infinite() {
        let report = evaluate(0, 100, Some(0));
        assert_eq!(report.realized_shortfall_bps, None);
        assert!(report.within_tolerance);
    }
}
