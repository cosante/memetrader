//! Publishes a passing [`crate::AlphaCandidate`] for `promote`/
//! `strategy` to consume. Refuses — never a soft warning — any
//! candidate whose mean walk-forward IC is below an owner-set floor,
//! when one is configured.

use chrono::Utc;

use crate::error::{AlphaError, AlphaResult};
use crate::{AlphaCandidate, IcReport};

/// Publishes `ic_report` as a named [`AlphaCandidate`]. `ic_floor` is
/// the owner's minimum acceptable mean walk-forward IC (absolute
/// value); `None` means no floor is configured yet and every
/// candidate passes. Floor comparisons always use the walk-forward
/// mean, never the single aggregate `ic`, so one lucky overall number
/// cannot paper over a mean that is actually weak out-of-sample.
pub fn publish(
    ic_report: &IcReport,
    name: impl Into<String>,
    feature_set_name: impl Into<String>,
    ic_floor: Option<f64>,
) -> AlphaResult<AlphaCandidate> {
    let name = name.into();

    if let Some(floor) = ic_floor {
        if ic_report.mean_walk_forward_ic.abs() < floor {
            return Err(AlphaError::BelowPublishFloor {
                name,
                ic: ic_report.mean_walk_forward_ic,
                floor,
            });
        }
    }

    Ok(AlphaCandidate {
        id: types::AlphaId::new(),
        name,
        feature_set_name: feature_set_name.into(),
        ic_report: ic_report.clone(),
        published_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(mean_wf_ic: f64) -> IcReport {
        IcReport {
            ic: mean_wf_ic,
            n: 100,
            walk_forward_ics: vec![mean_wf_ic],
            mean_walk_forward_ic: mean_wf_ic,
        }
    }

    #[test]
    fn no_floor_always_publishes() {
        assert!(publish(&report(0.0), "n", "fs", None).is_ok());
    }

    #[test]
    fn a_candidate_below_the_floor_is_refused() {
        let result = publish(&report(0.01), "weak", "fs", Some(0.05));
        assert!(result.is_err());
    }

    #[test]
    fn a_candidate_at_or_above_the_floor_publishes() {
        let result = publish(&report(0.10), "strong", "fs", Some(0.05));
        assert!(result.is_ok());
    }
}
