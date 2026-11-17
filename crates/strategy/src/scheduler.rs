//! Which strategies run on which cadence. A strategy with no entry
//! here is always due — the scheduler is opt-in throttling, not a
//! required allowlist.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use types::StrategyId;

/// How often one strategy should actually be evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cadence {
    pub every: Duration,
}

impl Cadence {
    pub fn every_seconds(seconds: i64) -> Self {
        Self {
            every: Duration::seconds(seconds),
        }
    }
}

#[derive(Default)]
pub struct Scheduler {
    entries: BTreeMap<StrategyId, (Cadence, Option<DateTime<Utc>>)>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_cadence(&mut self, strategy_id: StrategyId, cadence: Cadence) {
        self.entries.insert(strategy_id, (cadence, None));
    }

    /// True iff `strategy_id` has no cadence configured (always due),
    /// or enough time has elapsed since its last due run. Marks the
    /// strategy as having just run at `now` whenever it returns
    /// `true` — a caller should only call this once per tick per
    /// strategy.
    pub fn due(&mut self, strategy_id: StrategyId, now: DateTime<Utc>) -> bool {
        let Some((cadence, last_run)) = self.entries.get_mut(&strategy_id) else {
            return true;
        };

        let is_due = match last_run {
            None => true,
            Some(last) => now - *last >= cadence.every,
        };

        if is_due {
            *last_run = Some(now);
        }
        is_due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfigured_strategy_is_always_due() {
        let mut scheduler = Scheduler::new();
        let id = StrategyId::new();
        assert!(scheduler.due(id, Utc::now()));
        assert!(scheduler.due(id, Utc::now()));
    }

    #[test]
    fn a_configured_strategy_is_not_due_again_before_its_cadence() {
        let mut scheduler = Scheduler::new();
        let id = StrategyId::new();
        scheduler.set_cadence(id, Cadence::every_seconds(60));

        let t0 = Utc::now();
        assert!(scheduler.due(id, t0));
        assert!(!scheduler.due(id, t0 + Duration::seconds(10)));
        assert!(scheduler.due(id, t0 + Duration::seconds(61)));
    }
}
