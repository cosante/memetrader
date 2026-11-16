//! Identity of the automated actor that produced an intent or a vote.
//!
//! Per `plans/ss-2026-11-15/DECISIONS.md` item 6, memetrader is
//! agent-operated: Claude Code and Grok Bot run the loops, under policy the
//! owner sets separately. `AgentId` lets every intent, vote, and log line
//! say *which* agent produced it, for audit and for two-agent agreement
//! checks.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentId {
    ClaudeCode,
    GrokBot,
    /// Any future or bespoke agent identity, carrying its own name. Keep
    /// this distinct from the owner: the owner is never an `AgentId`,
    /// only a policy-setting human outside this enum.
    Other(String),
}

impl AgentId {
    pub fn as_str(&self) -> &str {
        match self {
            AgentId::ClaudeCode => "claude_code",
            AgentId::GrokBot => "grok_bot",
            AgentId::Other(name) => name.as_str(),
        }
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AgentId {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.trim().is_empty() {
            return Err(TypesError::malformed_id("AgentId"));
        }
        Ok(match s {
            "claude_code" => AgentId::ClaudeCode,
            "grok_bot" => AgentId::GrokBot,
            other => AgentId::Other(other.to_string()),
        })
    }
}
