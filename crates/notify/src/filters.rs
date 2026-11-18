//! Do not spam; collapse repeats. This filter gates the *optional*
//! channels (today, only [`crate::email`]) — the local file channel
//! in [`crate::file`] is written unconditionally and never collapsed,
//! since it is the owner's durable audit log, not an interruption.
//!
//! A notice collapses with a prior one of the **same kind** seen
//! inside the cooldown window; different kinds never collapse into
//! each other (a kill trip minutes after a daily report still reaches
//! the owner).

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::Notice;

/// Sliding per-kind cooldown: the same [`crate::NoticeKind`] seen
/// again inside `cooldown` of its last emission is collapsed.
#[derive(Debug, Clone)]
pub struct RepeatFilter {
    cooldown: Duration,
    last_emitted: HashMap<&'static str, DateTime<Utc>>,
}

impl RepeatFilter {
    pub fn new(cooldown: Duration) -> Self {
        Self {
            cooldown,
            last_emitted: HashMap::new(),
        }
    }

    /// `DECISIONS.md`-sized default: 15 minutes. Small enough that a
    /// real new kill trip or report is never meaningfully delayed, big
    /// enough to stop a looping automated trip from paging the owner
    /// once per retry.
    pub fn conservative_default() -> Self {
        Self::new(Duration::minutes(15))
    }

    /// `true` if `notice` should be emitted on the optional channel
    /// right now (and records `now` as the new last-emitted time for
    /// its kind); `false` if it collapses with a prior one still
    /// inside the cooldown window, in which case no state changes.
    pub fn should_emit(&mut self, notice: &Notice, now: DateTime<Utc>) -> bool {
        let key = notice.kind.label();
        match self.last_emitted.get(key) {
            Some(prev) if now.signed_duration_since(*prev) < self.cooldown => false,
            _ => {
                self.last_emitted.insert(key, now);
                true
            }
        }
    }
}

impl Default for RepeatFilter {
    fn default() -> Self {
        Self::conservative_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoticeKind;

    fn notice(kind: NoticeKind) -> Notice {
        Notice::new(kind, "t", "b")
    }

    #[test]
    fn first_notice_of_a_kind_always_emits() {
        let mut filter = RepeatFilter::new(Duration::minutes(15));
        let now = Utc::now();
        assert!(filter.should_emit(&notice(NoticeKind::KillTrip), now));
    }

    #[test]
    fn a_repeat_inside_the_cooldown_collapses() {
        let mut filter = RepeatFilter::new(Duration::minutes(15));
        let now = Utc::now();
        assert!(filter.should_emit(&notice(NoticeKind::KillTrip), now));
        assert!(!filter.should_emit(&notice(NoticeKind::KillTrip), now + Duration::minutes(5)));
    }

    #[test]
    fn a_repeat_after_the_cooldown_emits_again() {
        let mut filter = RepeatFilter::new(Duration::minutes(15));
        let now = Utc::now();
        assert!(filter.should_emit(&notice(NoticeKind::KillTrip), now));
        assert!(filter.should_emit(&notice(NoticeKind::KillTrip), now + Duration::minutes(16)));
    }

    #[test]
    fn different_kinds_never_collapse_each_other() {
        let mut filter = RepeatFilter::new(Duration::minutes(15));
        let now = Utc::now();
        assert!(filter.should_emit(&notice(NoticeKind::KillTrip), now));
        assert!(filter.should_emit(&notice(NoticeKind::DailyReport), now));
    }
}
