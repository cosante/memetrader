//! Two-agent agreement, keyed by matching intent hash, with TTL. Per
//! `DECISIONS.md` item 6, a large action needs both configured agents
//! to independently agree before it may proceed.
//!
//! **Real design decision**: `storage::VoteRecord` (FP-07) keys votes
//! by `types::VoteId` (a bare UUID) and has no `intent_hash` field —
//! grouping those rows by "did two agents agree on *the same action*"
//! was explicitly left to this crate by `storage`'s own doc comment.
//! Rather than add an `intent_hash` field to `storage::VoteRecord`
//! (a schema change outside this task's one-crate scope, and one every
//! other `storage` consumer would need to account for), this module
//! derives a [`types::VoteId`] deterministically from the
//! [`types::IntentHash`] itself ([`vote_id_for_intent_hash`]): two
//! agents independently hashing the same action land on the same
//! `VoteId` for free, so `storage`'s existing one-row-per-(vote_id,
//! agent) convention already does the right grouping without touching
//! its schema at all.

use std::collections::HashSet;

use chrono::{DateTime, Utc};

use crate::error::AgentResult;

/// Derives a stable [`types::VoteId`] from an [`types::IntentHash`] by
/// taking the first 16 bytes of its hex-encoded SHA-256 digest as the
/// UUID's own bytes. Two calls with the same `IntentHash` always
/// produce the same `VoteId`; different hashes produce different ids
/// with the same collision resistance as truncating any other
/// cryptographic digest to 128 bits.
pub fn vote_id_for_intent_hash(hash: &types::IntentHash) -> types::VoteId {
    let hex = &hash.0;
    let mut bytes = [0u8; 16];
    for (i, byte) in bytes.iter_mut().enumerate() {
        let pos = i * 2;
        // `IntentHash` is always a 64-hex-char SHA-256 digest
        // (`types::hash_intent`'s own output), so the first 32 hex
        // chars always exist; fall back to `0x00` defensively if a
        // caller ever hands in something shorter rather than panicking
        // on a slice-index-out-of-bounds.
        *byte = hex
            .get(pos..pos + 2)
            .and_then(|chunk| u8::from_str_radix(chunk, 16).ok())
            .unwrap_or(0);
    }
    types::VoteId::from_uuid(uuid::Uuid::from_bytes(bytes))
}

/// One agent's cast vote on one intent hash.
#[derive(Debug, Clone, PartialEq)]
pub struct Vote {
    pub agent: types::AgentId,
    pub approve: bool,
    pub intent_hash: types::IntentHash,
    pub reason: String,
    pub cast_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Casts and counts two-agent agreement on a given intent hash.
pub trait Voter {
    fn cast(&self, vote: &Vote) -> AgentResult<()>;

    /// How many distinct agents have an active (non-expired),
    /// approving vote on `intent_hash` as of `now`.
    fn agreement_count(
        &self,
        intent_hash: &types::IntentHash,
        now: DateTime<Utc>,
    ) -> AgentResult<u32>;

    /// Convenience: `agreement_count(...) >= required`.
    fn has_agreement(
        &self,
        intent_hash: &types::IntentHash,
        required: u32,
        now: DateTime<Utc>,
    ) -> AgentResult<bool> {
        Ok(self.agreement_count(intent_hash, now)? >= required)
    }
}

/// [`Voter`] backed directly by `storage::Store` — no in-memory vote
/// state of its own, so agreement survives a process restart exactly
/// as long as the underlying store does.
pub struct VoteTable<'a> {
    store: &'a dyn storage::Store,
}

impl<'a> VoteTable<'a> {
    pub fn new(store: &'a dyn storage::Store) -> Self {
        Self { store }
    }
}

impl Voter for VoteTable<'_> {
    fn cast(&self, vote: &Vote) -> AgentResult<()> {
        let record = storage::VoteRecord {
            vote_id: vote_id_for_intent_hash(&vote.intent_hash),
            agent: vote.agent.clone(),
            approve: vote.approve,
            reason: vote.reason.clone(),
            cast_at: vote.cast_at,
            expires_at: vote.expires_at,
        };
        self.store.cast_vote(&record)?;
        Ok(())
    }

    fn agreement_count(
        &self,
        intent_hash: &types::IntentHash,
        now: DateTime<Utc>,
    ) -> AgentResult<u32> {
        let vote_id = vote_id_for_intent_hash(intent_hash);
        let active = self.store.active_votes(now)?;
        let agreeing_agents: HashSet<types::AgentId> = active
            .into_iter()
            .filter(|record| record.vote_id == vote_id && record.approve)
            .map(|record| record.agent)
            .collect();
        Ok(agreeing_agents.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_hash(seed: &str) -> types::IntentHash {
        types::hash_intent(&seed.to_string()).unwrap()
    }

    #[test]
    fn same_intent_hash_always_derives_the_same_vote_id() {
        let hash = fixture_hash("same-intent");
        assert_eq!(
            vote_id_for_intent_hash(&hash),
            vote_id_for_intent_hash(&hash)
        );
    }

    #[test]
    fn different_intent_hashes_derive_different_vote_ids() {
        let a = vote_id_for_intent_hash(&fixture_hash("intent-a"));
        let b = vote_id_for_intent_hash(&fixture_hash("intent-b"));
        assert_ne!(a, b);
    }

    #[test]
    fn one_agent_cannot_clear_a_two_agent_threshold() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let table = VoteTable::new(&db);
        let hash = fixture_hash("large-trade");
        let now = Utc::now();

        table
            .cast(&Vote {
                agent: types::AgentId::ClaudeCode,
                approve: true,
                intent_hash: hash.clone(),
                reason: "looks good".to_string(),
                cast_at: now,
                expires_at: now + chrono::Duration::minutes(10),
            })
            .unwrap();

        assert!(!table.has_agreement(&hash, 2, now).unwrap());
        assert_eq!(table.agreement_count(&hash, now).unwrap(), 1);
    }

    #[test]
    fn two_distinct_agents_clear_the_threshold() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let table = VoteTable::new(&db);
        let hash = fixture_hash("large-trade");
        let now = Utc::now();
        let expires_at = now + chrono::Duration::minutes(10);

        for agent in [types::AgentId::ClaudeCode, types::AgentId::GrokBot] {
            table
                .cast(&Vote {
                    agent,
                    approve: true,
                    intent_hash: hash.clone(),
                    reason: "agreed".to_string(),
                    cast_at: now,
                    expires_at,
                })
                .unwrap();
        }

        assert!(table.has_agreement(&hash, 2, now).unwrap());
    }

    #[test]
    fn an_expired_vote_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let table = VoteTable::new(&db);
        let hash = fixture_hash("stale-vote");
        let cast_at = Utc::now() - chrono::Duration::hours(1);
        let expires_at = cast_at + chrono::Duration::minutes(10);

        table
            .cast(&Vote {
                agent: types::AgentId::ClaudeCode,
                approve: true,
                intent_hash: hash.clone(),
                reason: "stale".to_string(),
                cast_at,
                expires_at,
            })
            .unwrap();

        assert_eq!(table.agreement_count(&hash, Utc::now()).unwrap(), 0);
    }
}
