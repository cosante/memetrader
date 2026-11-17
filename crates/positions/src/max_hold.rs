//! Optional max-hold timer. FP-17's own file tree calls for this "from
//! policy", but `policy` (FP-06, see that crate's own `lib.rs` doc
//! comment: "Agents cannot write this crate's files") has no
//! max-hold-duration field in [`policy::Caps`], [`policy::Budget`], or
//! any other section today, and this crate is not the place to add one
//! — a future owner-approved `policy` change would add it there, and
//! this module's [`MaxHoldPolicy`] would then just be constructed from
//! that field instead of by hand. Until then, [`MaxHoldPolicy`] is this
//! crate's own small, explicit value a caller supplies per position
//! (e.g. a strategy that knows pump.fun curve snipes should auto-exit
//! after N minutes) — same shape policy would hand over, just not
//! policy-sourced yet. Documented here and in `README.md`, the same
//! convention every other documented-deviation crate in this workspace
//! already uses.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::exits::ExitReason;

/// A position open longer than `max_hold` (wall-clock, from
/// `opened_at`) is considered expired by [`MaxHoldPolicy::evaluate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaxHoldPolicy {
    pub max_hold_seconds: i64,
}

impl MaxHoldPolicy {
    pub fn new(max_hold: Duration) -> Self {
        Self {
            max_hold_seconds: max_hold.num_seconds(),
        }
    }

    pub fn from_seconds(max_hold_seconds: i64) -> Self {
        Self { max_hold_seconds }
    }

    pub fn max_hold(&self) -> Duration {
        Duration::seconds(self.max_hold_seconds)
    }

    /// `true` once `now - opened_at >= max_hold`. A negative
    /// `max_hold_seconds` (malformed, never constructed by this
    /// crate's own constructors but guarded here anyway) never expires
    /// — fail safe toward "never force-close", not toward "always
    /// force-close".
    pub fn is_expired(&self, opened_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        if self.max_hold_seconds < 0 {
            return false;
        }
        now - opened_at >= self.max_hold()
    }

    pub fn evaluate(&self, opened_at: DateTime<Utc>, now: DateTime<Utc>) -> Option<ExitReason> {
        self.is_expired(opened_at, now)
            .then_some(ExitReason::MaxHold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_younger_than_max_hold_is_not_expired() {
        let policy = MaxHoldPolicy::from_seconds(3_600);
        let opened_at = Utc::now() - Duration::minutes(30);
        assert!(!policy.is_expired(opened_at, Utc::now()));
        assert_eq!(policy.evaluate(opened_at, Utc::now()), None);
    }

    #[test]
    fn a_position_older_than_max_hold_is_expired() {
        let policy = MaxHoldPolicy::from_seconds(3_600);
        let opened_at = Utc::now() - Duration::hours(2);
        assert!(policy.is_expired(opened_at, Utc::now()));
        assert_eq!(
            policy.evaluate(opened_at, Utc::now()),
            Some(ExitReason::MaxHold)
        );
    }

    #[test]
    fn exactly_at_the_boundary_counts_as_expired() {
        let policy = MaxHoldPolicy::from_seconds(60);
        let now = Utc::now();
        let opened_at = now - Duration::seconds(60);
        assert!(policy.is_expired(opened_at, now));
    }

    #[test]
    fn a_negative_max_hold_never_expires() {
        let policy = MaxHoldPolicy::from_seconds(-1);
        let opened_at = Utc::now() - Duration::days(365);
        assert!(!policy.is_expired(opened_at, Utc::now()));
    }

    #[test]
    fn new_from_a_chrono_duration_round_trips_seconds() {
        let policy = MaxHoldPolicy::new(Duration::minutes(5));
        assert_eq!(policy.max_hold_seconds, 300);
        assert_eq!(policy.max_hold(), Duration::minutes(5));
    }
}
