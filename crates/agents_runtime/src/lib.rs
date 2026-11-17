//! `agents_runtime`: agent identities, idempotency, dry-run wrappers,
//! quotas, and two-agent votes. Every mutating call the two real
//! agents (Claude Code, Grok Bot) make is meant to pass through
//! [`AgentRuntime::guard`] first — the caller only runs its own
//! side-effecting action after `guard` returns
//! [`GuardDecision::Proceed`], and never re-runs it if `guard` returns
//! [`GuardDecision::Replay`] (the same idempotency key already
//! executed once).
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-33-agents_runtime.md` and
//! `plans/ss-2026-11-15/file-tree/33-agents_runtime.md` for the full
//! spec this crate implements.
//!
//! This crate never reads or logs a key, never clears the kill switch
//! (`anomaly.rs` can only *trip* it, via the same [`kill::KillSwitch`]
//! trait every other crate uses — the `owner-unkill` feature this
//! crate would need to clear one is never enabled here), and never
//! exposes an MCP tool that raises a cap.

#![forbid(unsafe_code)]

pub mod anomaly;
pub mod dry_run;
mod error;
pub mod idempotency;
pub mod identity;
pub mod playbook;
pub mod quotas;
pub mod votes;

use chrono::{DateTime, Utc};

pub use anomaly::AnomalyDetector;
pub use dry_run::DryRunGuard;
pub use error::{AgentError, AgentResult};
pub use idempotency::IdempotencyStore;
pub use identity::{AgentSession, IdentityGuard};
pub use quotas::{ActionKind, QuotaTracker, QuotaUse};
pub use votes::{vote_id_for_intent_hash, Vote, VoteTable, Voter};

/// A two-agent-agreement requirement attached to one call, if its size
/// or kind crosses `policy::VoteThresholds`. Deciding *whether* a call
/// needs this is the caller's job (it already has the
/// `policy::VoteThresholds`/`policy::Caps` values); `AgentRuntime`
/// only ever checks whatever `VoteRequirement` it is handed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoteRequirement {
    pub intent_hash: types::IntentHash,
    pub required_votes: u32,
}

/// Everything one guarded call needs to check.
#[derive(Debug, Clone)]
pub struct CallRequest {
    pub agent: types::AgentId,
    pub kind: ActionKind,
    pub idempotency_key: types::IdempotencyKey,
    /// `None` = caller did not say; see `dry_run.rs`.
    pub dry_run: Option<bool>,
    pub mode: types::Mode,
    pub quota_limit: policy::AgentQuota,
    pub vote_requirement: Option<VoteRequirement>,
}

/// What the caller should do after `guard` returns successfully.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardDecision {
    /// A new call: the caller's quota use was just recorded and it
    /// should now run its own action (as a dry run unless `dry_run`
    /// says otherwise).
    Proceed { dry_run: bool },
    /// This exact idempotency key already executed; the caller must
    /// not run its side-effecting action again. `claimed_at` is when
    /// the *first* attempt happened.
    Replay { claimed_at: DateTime<Utc> },
}

/// Wraps every mutating call with, in order: identity, idempotency,
/// dry-run resolution, vote agreement, and quota — see `guard`'s own
/// doc comment for the exact order and why.
pub trait AgentRuntime {
    fn guard(&self, request: &CallRequest) -> AgentResult<GuardDecision>;

    /// Record whether the action `guard` allowed actually succeeded,
    /// feeding `anomaly.rs`'s spike detector. Call this once per
    /// `Proceed` decision (never for a `Replay`, which did not run a
    /// new action).
    fn record_outcome(&self, success: bool, at: DateTime<Utc>);
}

/// The one real [`AgentRuntime`] implementation, composing every other
/// module in this crate.
pub struct DefaultAgentRuntime<'a> {
    identity: IdentityGuard,
    store: &'a dyn storage::Store,
    quotas: QuotaTracker,
    anomalies: AnomalyDetector,
}

impl<'a> DefaultAgentRuntime<'a> {
    pub fn new(identity: IdentityGuard, store: &'a dyn storage::Store) -> Self {
        Self {
            identity,
            store,
            quotas: QuotaTracker::new(),
            anomalies: AnomalyDetector::conservative_default(),
        }
    }

    pub fn standard(store: &'a dyn storage::Store) -> Self {
        Self::new(IdentityGuard::standard(), store)
    }

    pub fn anomaly_detector(&self) -> &AnomalyDetector {
        &self.anomalies
    }
}

impl AgentRuntime for DefaultAgentRuntime<'_> {
    fn guard(&self, request: &CallRequest) -> AgentResult<GuardDecision> {
        let now = Utc::now();

        // 1. Identity: a spoofed/untrusted agent is refused before
        // anything else is even checked.
        if let Err(err) = self.identity.authorize(&request.agent) {
            self.anomalies.record_denial(now);
            return Err(err);
        }

        // 2. Idempotency: a retry of an already-executed call short-
        // circuits here, before dry-run/vote/quota are re-evaluated
        // (those were already satisfied the first time; re-checking
        // them on a retry would double-count quota use for a call
        // that never ran a second side effect).
        let outcome = match IdempotencyStore::claim(self.store, &request.idempotency_key) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.anomalies.record_denial(now);
                return Err(err);
            }
        };
        if !outcome.is_first_attempt() {
            return Ok(GuardDecision::Replay {
                claimed_at: outcome.claimed_at(),
            });
        }

        // 3. Dry-run resolution.
        let dry_run_guard = match DryRunGuard::resolve(request.dry_run, request.mode) {
            Ok(guard) => guard,
            Err(err) => {
                self.anomalies.record_denial(now);
                return Err(err);
            }
        };

        // 4. Vote agreement, if this call needs it.
        if let Some(requirement) = &request.vote_requirement {
            let voter = VoteTable::new(self.store);
            let have = voter.agreement_count(&requirement.intent_hash, now)?;
            if have < requirement.required_votes {
                self.anomalies.record_denial(now);
                return Err(AgentError::VoteRequired {
                    intent_hash: requirement.intent_hash.clone(),
                    have,
                    required: requirement.required_votes,
                });
            }
        }

        // 5. Quota: checked (and, if it passes, recorded) last, so a
        // call refused at any earlier step never consumes the agent's
        // daily allowance.
        if let Err(err) =
            self.quotas
                .check_and_record(&request.agent, request.kind, &request.quota_limit)
        {
            self.anomalies.record_denial(now);
            return Err(err);
        }

        Ok(GuardDecision::Proceed {
            dry_run: dry_run_guard.is_dry_run(),
        })
    }

    fn record_outcome(&self, success: bool, at: DateTime<Utc>) {
        if !success {
            self.anomalies.record_error(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(
        agent: types::AgentId,
        key: &str,
        dry_run: Option<bool>,
        mode: types::Mode,
    ) -> CallRequest {
        CallRequest {
            agent,
            kind: ActionKind::Trade,
            idempotency_key: types::IdempotencyKey::new(key).unwrap(),
            dry_run,
            mode,
            quota_limit: policy::AgentQuota {
                max_trades_per_day: 10,
                max_posts_per_day: 10,
                max_launches_per_day: 10,
            },
            vote_requirement: None,
        }
    }

    #[test]
    fn a_spoofed_agent_is_refused_before_touching_idempotency() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);

        let req = request(
            types::AgentId::Other("spoofed".to_string()),
            "intent-1",
            None,
            types::Mode::Paper,
        );
        assert!(matches!(
            runtime.guard(&req),
            Err(AgentError::SpoofedIdentity(_))
        ));
    }

    #[test]
    fn a_fresh_call_proceeds_as_a_dry_run_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);

        let req = request(
            types::AgentId::ClaudeCode,
            "intent-1",
            None,
            types::Mode::Paper,
        );
        assert_eq!(
            runtime.guard(&req).unwrap(),
            GuardDecision::Proceed { dry_run: true }
        );
    }

    #[test]
    fn the_same_idempotency_key_replays_instead_of_double_executing() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);

        let req = request(
            types::AgentId::ClaudeCode,
            "intent-1",
            None,
            types::Mode::Paper,
        );
        let first = runtime.guard(&req).unwrap();
        assert_eq!(first, GuardDecision::Proceed { dry_run: true });

        let second = runtime.guard(&req).unwrap();
        assert!(matches!(second, GuardDecision::Replay { .. }));

        // A replay must not have consumed a second unit of quota.
        assert_eq!(
            runtime
                .quotas
                .used_by(&types::AgentId::ClaudeCode)
                .trades_today,
            1
        );
    }

    #[test]
    fn a_vote_requirement_blocks_until_two_agents_agree() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);
        let hash = types::hash_intent(&"big-trade".to_string()).unwrap();

        let mut req = request(
            types::AgentId::ClaudeCode,
            "intent-1",
            None,
            types::Mode::Paper,
        );
        req.vote_requirement = Some(VoteRequirement {
            intent_hash: hash.clone(),
            required_votes: 2,
        });

        assert!(matches!(
            runtime.guard(&req),
            Err(AgentError::VoteRequired { .. })
        ));

        let now = Utc::now();
        let voter = VoteTable::new(&db);
        for agent in [types::AgentId::ClaudeCode, types::AgentId::GrokBot] {
            voter
                .cast(&Vote {
                    agent,
                    approve: true,
                    intent_hash: hash.clone(),
                    reason: "agreed".to_string(),
                    cast_at: now,
                    expires_at: now + chrono::Duration::minutes(10),
                })
                .unwrap();
        }

        // Retrying the exact same idempotency key now would replay,
        // not re-check the vote — use a fresh key for this call.
        let mut second_req = request(
            types::AgentId::ClaudeCode,
            "intent-2",
            None,
            types::Mode::Paper,
        );
        second_req.vote_requirement = Some(VoteRequirement {
            intent_hash: hash,
            required_votes: 2,
        });
        assert_eq!(
            runtime.guard(&second_req).unwrap(),
            GuardDecision::Proceed { dry_run: true }
        );
    }

    #[test]
    fn explicit_live_execution_requires_live_mode() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);

        let req = request(
            types::AgentId::ClaudeCode,
            "intent-1",
            Some(false),
            types::Mode::Paper,
        );
        assert!(matches!(
            runtime.guard(&req),
            Err(AgentError::LiveNotPermitted(_))
        ));
    }

    #[test]
    fn quota_exceeded_refuses_a_fresh_idempotency_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let runtime = DefaultAgentRuntime::standard(&db);

        let mut req = request(
            types::AgentId::ClaudeCode,
            "intent-1",
            None,
            types::Mode::Paper,
        );
        req.quota_limit = policy::AgentQuota {
            max_trades_per_day: 1,
            max_posts_per_day: 0,
            max_launches_per_day: 0,
        };
        assert_eq!(
            runtime.guard(&req).unwrap(),
            GuardDecision::Proceed { dry_run: true }
        );

        req.idempotency_key = types::IdempotencyKey::new("intent-2").unwrap();
        assert!(matches!(
            runtime.guard(&req),
            Err(AgentError::QuotaExceeded { .. })
        ));
    }
}
