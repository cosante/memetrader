//! Itemized cost of actually landing a trade: priority fee, Jito tip, and
//! venue fee, each a named line so a report can show the owner where the
//! money actually went instead of one opaque total — same philosophy
//! `types::pnl::FeeLine`/`TipLine` use for post-trade accounting. This
//! module stays in `Lamports` (not `UsdMicros`): `simulate` has no price
//! oracle of its own, so a USD conversion is left to whichever downstream
//! crate (`report`, `promote`) already has one.

use serde::{Deserialize, Serialize};

use types::Lamports;

/// What the caller intends to pay to try to land this one transaction,
/// before the simulation runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeePlan {
    pub priority_fee_lamports: Lamports,
    pub jito_tip_lamports: Lamports,
    /// Venue/program fee, in basis points of the trade's lamport notional
    /// (e.g. pump.fun's bonding-curve fee). `0` for a venue with no
    /// separate fee on top of the swap itself.
    pub venue_fee_bps: u32,
}

impl FeePlan {
    pub fn none() -> Self {
        Self {
            priority_fee_lamports: Lamports::ZERO,
            jito_tip_lamports: Lamports::ZERO,
            venue_fee_bps: 0,
        }
    }
}

/// One named cost line, in lamports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeLineLamports {
    pub label: String,
    pub amount_lamports: Lamports,
}

/// The itemized cost report attached to a [`crate::report::SimReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeReport {
    pub lines: Vec<FeeLineLamports>,
    /// `None` when the caller did not supply a trade notional
    /// (`spend_lamports`) to compute a bps-based venue fee against —
    /// never a silently-assumed zero.
    pub venue_fee_lamports: Option<Lamports>,
    pub total_lamports: Lamports,
}

impl Default for FeeReport {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            venue_fee_lamports: None,
            total_lamports: Lamports::ZERO,
        }
    }
}

/// `notional_lamports * bps / 10_000`, computed in `u128` so it never
/// overflows `u64` math before the final divide.
fn bps_of(notional_lamports: Lamports, bps: u32) -> Lamports {
    let value = (notional_lamports.0 as u128 * bps as u128) / 10_000u128;
    Lamports(value.min(u64::MAX as u128) as u64)
}

fn sum_saturating(amounts: impl IntoIterator<Item = Lamports>) -> Lamports {
    amounts
        .into_iter()
        .fold(Lamports::ZERO, |acc, next| match acc.checked_add(next) {
            Ok(sum) => sum,
            // Only reachable at notional sizes this workspace will never
            // actually see (sums above u64::MAX lamports); saturate
            // rather than panic.
            Err(_) => Lamports(u64::MAX),
        })
}

/// Builds the full [`FeeReport`] for one [`FeePlan`], optionally against a
/// known trade notional (`spend_lamports`) to turn `venue_fee_bps` into a
/// real lamport figure.
pub fn build_report(plan: &FeePlan, spend_lamports: Option<Lamports>) -> FeeReport {
    let mut lines = vec![
        FeeLineLamports {
            label: "priority_fee".to_string(),
            amount_lamports: plan.priority_fee_lamports,
        },
        FeeLineLamports {
            label: "jito_tip".to_string(),
            amount_lamports: plan.jito_tip_lamports,
        },
    ];

    let venue_fee_lamports = spend_lamports.map(|spend| bps_of(spend, plan.venue_fee_bps));
    if let Some(venue_fee) = venue_fee_lamports {
        lines.push(FeeLineLamports {
            label: "venue_fee".to_string(),
            amount_lamports: venue_fee,
        });
    }

    let total_lamports = sum_saturating(lines.iter().map(|line| line.amount_lamports));

    FeeReport {
        lines,
        venue_fee_lamports,
        total_lamports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_with_no_fees_reports_a_zero_total() {
        let report = build_report(&FeePlan::none(), None);
        assert_eq!(report.total_lamports, Lamports::ZERO);
        assert!(report.venue_fee_lamports.is_none());
    }

    #[test]
    fn priority_fee_and_tip_always_appear_as_their_own_lines() {
        let plan = FeePlan {
            priority_fee_lamports: Lamports(5_000),
            jito_tip_lamports: Lamports(10_000),
            venue_fee_bps: 0,
        };
        let report = build_report(&plan, None);
        let labels: Vec<&str> = report.lines.iter().map(|l| l.label.as_str()).collect();
        assert!(labels.contains(&"priority_fee"));
        assert!(labels.contains(&"jito_tip"));
        assert_eq!(report.total_lamports, Lamports(15_000));
    }

    #[test]
    fn a_venue_fee_bps_against_a_known_spend_becomes_a_real_lamport_line() {
        let plan = FeePlan {
            priority_fee_lamports: Lamports::ZERO,
            jito_tip_lamports: Lamports::ZERO,
            venue_fee_bps: 100, // 1%
        };
        let report = build_report(&plan, Some(Lamports(1_000_000)));
        assert_eq!(report.venue_fee_lamports, Some(Lamports(10_000)));
        assert_eq!(report.total_lamports, Lamports(10_000));
    }

    #[test]
    fn with_no_spend_the_venue_fee_line_is_absent_not_zero() {
        let plan = FeePlan {
            priority_fee_lamports: Lamports::ZERO,
            jito_tip_lamports: Lamports::ZERO,
            venue_fee_bps: 100,
        };
        let report = build_report(&plan, None);
        assert!(report.venue_fee_lamports.is_none());
        assert!(!report.lines.iter().any(|l| l.label == "venue_fee"));
    }

    #[test]
    fn bps_of_never_overflows_at_large_notional() {
        let fee = bps_of(Lamports(u64::MAX), 10_000);
        assert_eq!(fee, Lamports(u64::MAX));
    }
}
