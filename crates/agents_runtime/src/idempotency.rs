//! Required idempotency key: a retried call with the same key never
//! double-executes. This module only decides *whether* a key is a
//! first attempt or a replay — the one-row-per-key claim itself lives
//! in `storage` (FP-07), so a claim is durable across a process
//! restart, not just an in-memory guard.

use crate::error::AgentResult;

/// Anything that can atomically claim an idempotency key. Implemented
/// for any `storage::Store` (including `&dyn storage::Store`, since a
/// trait object implements the trait it is an object of) — this crate
/// does not wrap `storage` in a bespoke type for this, since
/// `storage::Store::claim_idempotency_key` is already exactly the
/// check-then-insert primitive this trait needs.
pub trait IdempotencyStore {
    fn claim(&self, key: &types::IdempotencyKey) -> AgentResult<storage::IdempotencyOutcome>;
}

impl<S: storage::Store + ?Sized> IdempotencyStore for S {
    fn claim(&self, key: &types::IdempotencyKey) -> AgentResult<storage::IdempotencyOutcome> {
        Ok(self.claim_idempotency_key(key)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_claim_is_a_first_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let key = types::IdempotencyKey::new("intent-1").unwrap();

        let outcome = IdempotencyStore::claim(&db, &key).unwrap();
        assert!(outcome.is_first_attempt());
    }

    #[test]
    fn a_repeated_claim_is_not_a_first_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let key = types::IdempotencyKey::new("intent-1").unwrap();

        let first = IdempotencyStore::claim(&db, &key).unwrap();
        let second = IdempotencyStore::claim(&db, &key).unwrap();
        assert!(first.is_first_attempt());
        assert!(!second.is_first_attempt());
        assert_eq!(first.claimed_at(), second.claimed_at());
    }
}
