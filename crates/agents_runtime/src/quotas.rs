//! Per-agent counters against `policy::AgentQuota`'s daily limits.
//! Distinct from `policy::QuotaTable` (which only holds the owner's
//! configured *limits*) — this module tracks how much of today's
//! allowance one agent has actually *used*, process-local (reset on
//! restart; a future `report`/`storage` extension could persist this,
//! out of this task's scope — see `README.md`).

use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::{AgentError, AgentResult};

/// Which kind of quota-limited action a call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Trade,
    Post,
    Launch,
}

impl ActionKind {
    fn label(self) -> &'static str {
        match self {
            ActionKind::Trade => "trades",
            ActionKind::Post => "posts",
            ActionKind::Launch => "launches",
        }
    }

    fn limit(self, quota: &policy::AgentQuota) -> u32 {
        match self {
            ActionKind::Trade => quota.max_trades_per_day,
            ActionKind::Post => quota.max_posts_per_day,
            ActionKind::Launch => quota.max_launches_per_day,
        }
    }
}

/// How much of today's allowance one agent has used, per
/// [`ActionKind`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuotaUse {
    pub trades_today: u32,
    pub posts_today: u32,
    pub launches_today: u32,
}

impl QuotaUse {
    fn used(&self, kind: ActionKind) -> u32 {
        match kind {
            ActionKind::Trade => self.trades_today,
            ActionKind::Post => self.posts_today,
            ActionKind::Launch => self.launches_today,
        }
    }

    fn increment(&mut self, kind: ActionKind) {
        match kind {
            ActionKind::Trade => self.trades_today += 1,
            ActionKind::Post => self.posts_today += 1,
            ActionKind::Launch => self.launches_today += 1,
        }
    }
}

/// Process-local tracker of [`QuotaUse`] per [`types::AgentId`].
#[derive(Debug, Default)]
pub struct QuotaTracker {
    per_agent: Mutex<HashMap<types::AgentId, QuotaUse>>,
}

impl QuotaTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn used_by(&self, agent: &types::AgentId) -> QuotaUse {
        self.per_agent
            .lock()
            .expect("quota tracker mutex poisoned")
            .get(agent)
            .copied()
            .unwrap_or_default()
    }

    /// Checks `kind` against `limit`'s configured ceiling for `agent`
    /// and, only if still within the limit, records the use. Returns
    /// [`AgentError::QuotaExceeded`] without recording anything when
    /// the agent is already at (or past) the limit — an unconfigured
    /// agent has a zero limit for every kind (`policy::AgentQuota`'s
    /// own fail-closed default), so this refuses by default until the
    /// owner configures a real allowance.
    pub fn check_and_record(
        &self,
        agent: &types::AgentId,
        kind: ActionKind,
        limit: &policy::AgentQuota,
    ) -> AgentResult<()> {
        let mut table = self.per_agent.lock().expect("quota tracker mutex poisoned");
        let entry = table.entry(agent.clone()).or_default();
        let used = entry.used(kind);
        let max = kind.limit(limit);
        if used >= max {
            return Err(AgentError::QuotaExceeded {
                agent: agent.clone(),
                kind: kind.label(),
                used,
                limit: max,
            });
        }
        entry.increment(kind);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfigured_agent_has_zero_quota_and_is_refused() {
        let tracker = QuotaTracker::new();
        let quota = policy::AgentQuota::default();
        let result =
            tracker.check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota);
        assert!(matches!(result, Err(AgentError::QuotaExceeded { .. })));
    }

    #[test]
    fn use_is_tracked_per_agent_and_binds_at_the_limit() {
        let tracker = QuotaTracker::new();
        let quota = policy::AgentQuota {
            max_trades_per_day: 2,
            max_posts_per_day: 0,
            max_launches_per_day: 0,
        };

        tracker
            .check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota)
            .unwrap();
        tracker
            .check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota)
            .unwrap();
        let third =
            tracker.check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota);
        assert!(matches!(third, Err(AgentError::QuotaExceeded { .. })));

        assert_eq!(tracker.used_by(&types::AgentId::ClaudeCode).trades_today, 2);
        // A different agent's own allowance is untouched.
        assert_eq!(tracker.used_by(&types::AgentId::GrokBot).trades_today, 0);
    }
}
