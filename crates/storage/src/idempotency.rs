//! Idempotency key table so retries do not double-send. A key is
//! claimed at most once; a second claim attempt with the same key is
//! told exactly when the first claim happened instead of silently
//! succeeding, so callers can decide to replay the original result
//! rather than re-sending.

use chrono::{DateTime, Utc};
use redb::ReadableTable;
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::IDEMPOTENCY;
use crate::Db;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct IdempotencyEntry {
    key: String,
    claimed_at: DateTime<Utc>,
}

/// Result of attempting to claim an idempotency key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IdempotencyOutcome {
    /// This call claimed the key; it is the first attempt.
    Claimed { claimed_at: DateTime<Utc> },
    /// Some earlier call already claimed this key.
    AlreadyClaimed { claimed_at: DateTime<Utc> },
}

impl IdempotencyOutcome {
    pub fn is_first_attempt(&self) -> bool {
        matches!(self, IdempotencyOutcome::Claimed { .. })
    }

    pub fn claimed_at(&self) -> DateTime<Utc> {
        match self {
            IdempotencyOutcome::Claimed { claimed_at }
            | IdempotencyOutcome::AlreadyClaimed { claimed_at } => *claimed_at,
        }
    }
}

/// Atomically check-then-insert within one write transaction: redb only
/// ever has one writer at a time, so there is no race window between the
/// `get` and the `insert` below.
pub(crate) fn claim(db: &Db, key: &types::IdempotencyKey) -> StorageResult<IdempotencyOutcome> {
    let write_txn = db.database.begin_write()?;
    let outcome;
    {
        let mut table = write_txn.open_table(IDEMPOTENCY)?;
        // Materialize the existing row (if any) into owned bytes *before*
        // the `else` branch's mutable `insert` call below — holding onto
        // the `AccessGuard` from `.get()` across that point would keep an
        // immutable borrow of `table` alive at the same time as the
        // mutable one `insert` needs.
        let existing_bytes: Option<Vec<u8>> =
            table.get(key.as_str())?.map(|guard| guard.value().to_vec());
        if let Some(bytes) = existing_bytes {
            let entry: IdempotencyEntry = serde_json::from_slice(&bytes)?;
            outcome = IdempotencyOutcome::AlreadyClaimed {
                claimed_at: entry.claimed_at,
            };
        } else {
            let entry = IdempotencyEntry {
                key: key.as_str().to_string(),
                claimed_at: Utc::now(),
            };
            let bytes = serde_json::to_vec(&entry)?;
            table.insert(key.as_str(), bytes.as_slice())?;
            outcome = IdempotencyOutcome::Claimed {
                claimed_at: entry.claimed_at,
            };
        }
    }
    write_txn.commit()?;
    tracing::debug!(key = %key, first_attempt = outcome.is_first_attempt(), "storage: idempotency key claim");
    Ok(outcome)
}
