//! Per-agent daily quotas. Distinct from `caps.rs` (which bounds the
//! workspace as a whole) and `votes.rs` (which decides when two agents
//! must agree) — this is the per-agent rate limit: how much *one*
//! `AgentId` (Claude Code, Grok Bot, ...) may do on its own today.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use types::AgentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AgentQuota {
    #[serde(default)]
    pub max_trades_per_day: u32,
    #[serde(default)]
    pub max_posts_per_day: u32,
    #[serde(default)]
    pub max_launches_per_day: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct QuotaTable {
    /// Keyed by `AgentId::as_str()`. An agent with no entry here gets
    /// [`AgentQuota::default`] — all zeros, i.e. no quota configured
    /// means no allowance, same fail-closed default as `budget.rs`.
    #[serde(default)]
    per_agent: BTreeMap<String, AgentQuota>,
}

impl QuotaTable {
    pub fn new(entries: impl IntoIterator<Item = (AgentId, AgentQuota)>) -> Self {
        Self {
            per_agent: entries
                .into_iter()
                .map(|(agent, quota)| (agent.as_str().to_string(), quota))
                .collect(),
        }
    }

    pub fn for_agent(&self, agent: &AgentId) -> AgentQuota {
        self.per_agent
            .get(agent.as_str())
            .copied()
            .unwrap_or_default()
    }

    pub fn set_for_agent(&mut self, agent: &AgentId, quota: AgentQuota) {
        self.per_agent.insert(agent.as_str().to_string(), quota);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_agent_gets_a_zero_quota() {
        let table = QuotaTable::default();
        let quota = table.for_agent(&AgentId::ClaudeCode);
        assert_eq!(quota.max_trades_per_day, 0);
        assert_eq!(quota.max_posts_per_day, 0);
        assert_eq!(quota.max_launches_per_day, 0);
    }

    #[test]
    fn configured_agent_gets_its_own_quota() {
        let table = QuotaTable::new([(
            AgentId::GrokBot,
            AgentQuota {
                max_trades_per_day: 10,
                max_posts_per_day: 5,
                max_launches_per_day: 1,
            },
        )]);
        let quota = table.for_agent(&AgentId::GrokBot);
        assert_eq!(quota.max_trades_per_day, 10);
        // A different agent not in the table still gets zero.
        assert_eq!(table.for_agent(&AgentId::ClaudeCode).max_trades_per_day, 0);
    }

    #[test]
    fn set_for_agent_updates_in_place() {
        let mut table = QuotaTable::default();
        table.set_for_agent(
            &AgentId::ClaudeCode,
            AgentQuota {
                max_trades_per_day: 20,
                max_posts_per_day: 0,
                max_launches_per_day: 0,
            },
        );
        assert_eq!(table.for_agent(&AgentId::ClaudeCode).max_trades_per_day, 20);
    }
}
