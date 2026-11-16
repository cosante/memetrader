//! Duplicate idempotency keys are rejected (surfaced as `AlreadyClaimed`,
//! not silently re-claimed) so a retried intent can be replayed safely
//! instead of double-sent.

use storage::{IdempotencyOutcome, Store};

#[test]
fn second_claim_of_the_same_key_is_already_claimed() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("idem.redb")).unwrap();

    let key = types::IdempotencyKey::new("retry-of-buy-abc123").unwrap();

    let first = db.claim_idempotency_key(&key).unwrap();
    assert!(matches!(first, IdempotencyOutcome::Claimed { .. }));

    let second = db.claim_idempotency_key(&key).unwrap();
    match second {
        IdempotencyOutcome::AlreadyClaimed { claimed_at } => {
            assert_eq!(claimed_at, first.claimed_at());
        }
        IdempotencyOutcome::Claimed { .. } => {
            panic!("a second claim of the same key must not report Claimed")
        }
    }
}

#[test]
fn different_keys_each_claim_independently() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("idem-distinct.redb")).unwrap();

    let key_a = types::IdempotencyKey::new("intent-a").unwrap();
    let key_b = types::IdempotencyKey::new("intent-b").unwrap();

    assert!(db.claim_idempotency_key(&key_a).unwrap().is_first_attempt());
    assert!(db.claim_idempotency_key(&key_b).unwrap().is_first_attempt());
    // Re-claiming `a` after `b` was claimed must still say "already claimed",
    // proving the two keys are tracked independently rather than as one
    // "any key seen" flag.
    assert!(!db.claim_idempotency_key(&key_a).unwrap().is_first_attempt());
}
