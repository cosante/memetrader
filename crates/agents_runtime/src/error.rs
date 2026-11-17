//! `AgentError`: every way `AgentRuntime::guard` can refuse a call.

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// The caller claimed an [`types::AgentId`] this runtime was not
    /// configured to trust. See `identity.rs`.
    #[error("agent identity {0:?} is not on the trusted-agent allowlist")]
    SpoofedIdentity(types::AgentId),

    /// `dry_run: Some(false)` was requested but `types::Mode` does not
    /// permit a live send. See `dry_run.rs`.
    #[error("live execution requires Mode::Live; current mode is {0}")]
    LiveNotPermitted(types::Mode),

    /// A vote requirement was attached to this call and not enough
    /// distinct, non-expired, approving agents have agreed on the same
    /// intent hash yet.
    #[error("vote required: {have}/{required} agreeing agents for intent hash {intent_hash}")]
    VoteRequired {
        intent_hash: types::IntentHash,
        have: u32,
        required: u32,
    },

    /// This agent has already used its daily allowance for this kind of
    /// action.
    #[error("quota exceeded for agent {agent:?}: {used}/{limit} {kind} today")]
    QuotaExceeded {
        agent: types::AgentId,
        kind: &'static str,
        used: u32,
        limit: u32,
    },

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("kill switch error: {0}")]
    Kill(#[from] kill::KillError),

    #[error("intent hash error: {0}")]
    Types(#[from] types::TypesError),
}

pub type AgentResult<T> = Result<T, AgentError>;
