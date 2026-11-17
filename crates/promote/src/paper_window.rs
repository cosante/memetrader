//! Requires a paper (or replay) track record of a minimum length before a
//! candidate may even be considered for `types::Mode::Live`, if the owner
//! set that gate. This is independent of — and checked before —
//! [`crate::gates::PromotionGate`]'s numeric thresholds: a candidate can
//! have a great IC on day one and still not be live-eligible simply
//! because it hasn't run long enough yet.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// `min_paper_days` is the only field: the owner either requires a paper
/// window before live promotion or sets it to `0` to disable the
/// requirement entirely.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaperWindowRequirement {
    pub min_paper_days: i64,
}

impl Default for PaperWindowRequirement {
    /// A week of real paper running before anything is even eligible for
    /// a live vote.
    fn default() -> Self {
        Self { min_paper_days: 7 }
    }
}

impl PaperWindowRequirement {
    pub const DISABLED: PaperWindowRequirement = PaperWindowRequirement { min_paper_days: 0 };

    /// Whole days elapsed between `paper_started_at` and `now`. Negative
    /// (a `paper_started_at` in the future) is clamped to `0` rather than
    /// going negative, so a caller never accidentally satisfies the
    /// requirement with a clock skew bug.
    pub fn days_elapsed(paper_started_at: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
        (now - paper_started_at).num_days().max(0)
    }

    pub fn satisfied(&self, paper_started_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        Self::days_elapsed(paper_started_at, now) >= self.min_paper_days
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn disabled_requirement_is_always_satisfied() {
        let now = Utc::now();
        assert!(PaperWindowRequirement::DISABLED.satisfied(now, now));
    }

    #[test]
    fn a_week_old_paper_run_satisfies_the_default_requirement() {
        let now = Utc::now();
        let started = now - Duration::days(8);
        assert!(PaperWindowRequirement::default().satisfied(started, now));
    }

    #[test]
    fn a_fresh_paper_run_does_not_satisfy_the_default_requirement() {
        let now = Utc::now();
        let started = now - Duration::hours(2);
        assert!(!PaperWindowRequirement::default().satisfied(started, now));
    }

    #[test]
    fn a_future_start_clamps_to_zero_days_elapsed() {
        let now = Utc::now();
        let started = now + Duration::days(5);
        assert_eq!(PaperWindowRequirement::days_elapsed(started, now), 0);
    }
}
