//! Bind a call to an [`types::AgentId`]; a claimed identity this
//! runtime was not configured to trust is denied, not silently
//! accepted. This is the one place "which agent is calling" is ever
//! trusted inside this crate — every other module (`votes`, `quotas`,
//! `idempotency`) takes an already-authorized `AgentId` as a plain
//! parameter.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::{AgentError, AgentResult};

/// One call's bound identity: which agent, and when this particular
/// call/session started. Carries no secret material — just enough to
/// correlate a sequence of guarded calls back to one agent run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSession {
    pub agent: types::AgentId,
    pub session_id: Uuid,
    pub started_at: DateTime<Utc>,
}

impl AgentSession {
    pub fn start(agent: types::AgentId) -> Self {
        Self {
            agent,
            session_id: Uuid::new_v4(),
            started_at: Utc::now(),
        }
    }
}

/// The set of agent identities this runtime trusts. Per
/// `DECISIONS.md` item 6, memetrader is agent-operated by exactly two
/// real agents — [`IdentityGuard::standard`] is the default allowlist
/// of just those two; a caller claiming anything else (including a
/// freeform `AgentId::Other(name)`) is refused outright rather than
/// silently admitted as a new, unreviewed agent.
#[derive(Debug, Clone)]
pub struct IdentityGuard {
    allowed: HashSet<types::AgentId>,
}

impl IdentityGuard {
    pub fn new(allowed: impl IntoIterator<Item = types::AgentId>) -> Self {
        Self {
            allowed: allowed.into_iter().collect(),
        }
    }

    /// `ClaudeCode` and `GrokBot` only — the two real agents this
    /// workspace is built for.
    pub fn standard() -> Self {
        Self::new([types::AgentId::ClaudeCode, types::AgentId::GrokBot])
    }

    /// Refuses (does not panic, does not silently add) any `AgentId`
    /// not already on the allowlist, including a spoofed/freeform
    /// `AgentId::Other`.
    pub fn authorize(&self, claimed: &types::AgentId) -> AgentResult<()> {
        if self.allowed.contains(claimed) {
            Ok(())
        } else {
            Err(AgentError::SpoofedIdentity(claimed.clone()))
        }
    }

    pub fn authorized_agents(&self) -> impl Iterator<Item = &types::AgentId> {
        self.allowed.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_guard_authorizes_claude_code_and_grok_bot() {
        let guard = IdentityGuard::standard();
        assert!(guard.authorize(&types::AgentId::ClaudeCode).is_ok());
        assert!(guard.authorize(&types::AgentId::GrokBot).is_ok());
    }

    #[test]
    fn standard_guard_denies_a_spoofed_other_identity() {
        let guard = IdentityGuard::standard();
        let spoofed = types::AgentId::Other("totally-legit-agent".to_string());
        assert!(matches!(
            guard.authorize(&spoofed),
            Err(AgentError::SpoofedIdentity(_))
        ));
    }

    #[test]
    fn a_session_binds_to_the_agent_it_started_for() {
        let session = AgentSession::start(types::AgentId::ClaudeCode);
        assert_eq!(session.agent, types::AgentId::ClaudeCode);
    }
}
