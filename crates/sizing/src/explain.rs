//! Agent-readable breakdown of why a [`crate::SizeDecision`]'s final
//! size is what it is: base fraction, the Kelly edge behind it (if
//! any), the compounding multiplier applied, whether a correlation
//! cut fired, and whether the owner's cap ultimately clamped it.
//! Every decision this crate makes can say why, per `DECISIONS.md`
//! item 6 — the primary interface is agents reading
//! [`types::Explanation`], not a human clicking a dashboard.

use types::{Explanation, Reason, UsdMicros};

use crate::kelly::KellyEstimate;
use crate::Fraction;

pub fn explain_decision(
    base_fraction: Fraction,
    compounding_multiplier: f64,
    kelly_estimate: Option<&KellyEstimate>,
    correlation_cut_applied: bool,
    requested_usd_micros: UsdMicros,
    capped_usd_micros: UsdMicros,
) -> Explanation {
    let mut explanation = Explanation::new(format!(
        "sized {capped_usd_micros} from a base fraction of {:.4} of equity",
        base_fraction.value(),
    ));

    explanation = explanation.with_reason(Reason::weighted(
        "base_fraction",
        format!(
            "base sizing fraction of equity: {:.6}",
            base_fraction.value()
        ),
        base_fraction.value(),
    ));

    if let Some(estimate) = kelly_estimate {
        explanation = explanation.with_reason(Reason::weighted(
            "kelly_full",
            format!(
                "full kelly from win_rate={:.4}, payoff_ratio={:.4}: {:.6}",
                estimate.win_rate,
                estimate.payoff_ratio,
                estimate.full_kelly_fraction()
            ),
            estimate.full_kelly_fraction(),
        ));
        if let Some(sample_size) = estimate.sample_size {
            let confidence = estimate.edge_confidence().unwrap_or(1.0);
            explanation = explanation.with_reason(Reason::weighted(
                "kelly_edge_confidence",
                format!("edge confidence from a sample of {sample_size} trades: {confidence:.4}"),
                confidence,
            ));
        }
    }

    explanation = explanation.with_reason(Reason::weighted(
        "compounding_multiplier",
        format!("compounding growth multiplier applied: {compounding_multiplier:.6}"),
        compounding_multiplier,
    ));

    if correlation_cut_applied {
        explanation = explanation.with_reason(Reason::new(
            "correlation_cut",
            "requested size was cut by the correlation guard: too much of the book is already in this mint",
        ));
    }

    if capped_usd_micros.0 < requested_usd_micros.0 {
        explanation = explanation.with_reason(Reason::new(
            "owner_cap_applied",
            format!(
                "requested {requested_usd_micros} was clamped down to {capped_usd_micros} by the owner's current caps"
            ),
        ));
    }

    explanation
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    #[test]
    fn an_uncapped_decision_has_no_owner_cap_reason() {
        let explanation = explain_decision(
            Fraction::new(0.1).unwrap(),
            1.0,
            None,
            false,
            usd(100.0),
            usd(100.0),
        );
        assert!(!explanation
            .reasons
            .iter()
            .any(|r| r.code == "owner_cap_applied"));
    }

    #[test]
    fn a_capped_decision_records_the_owner_cap_reason() {
        let explanation = explain_decision(
            Fraction::new(1.0).unwrap(),
            1.0,
            None,
            false,
            usd(1_000.0),
            usd(200.0),
        );
        assert!(explanation
            .reasons
            .iter()
            .any(|r| r.code == "owner_cap_applied"));
    }

    #[test]
    fn a_correlation_cut_is_recorded_when_applied() {
        let explanation = explain_decision(
            Fraction::new(0.5).unwrap(),
            1.0,
            None,
            true,
            usd(500.0),
            usd(100.0),
        );
        assert!(explanation
            .reasons
            .iter()
            .any(|r| r.code == "correlation_cut"));
    }

    #[test]
    fn a_kelly_estimate_adds_a_kelly_full_reason() {
        let estimate = KellyEstimate::new(0.6, 2.0).unwrap();
        let explanation = explain_decision(
            Fraction::new(0.1).unwrap(),
            1.0,
            Some(&estimate),
            false,
            usd(100.0),
            usd(100.0),
        );
        assert!(explanation.reasons.iter().any(|r| r.code == "kelly_full"));
    }
}
