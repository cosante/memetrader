//! Retention policy for raw ticks vs aggregates.
//!
//! `signals` is this crate's "raw tick"-equivalent collection: high
//! volume, cheap to re-derive from a fresh alpha scan, and never the
//! thing an audit needs years later. `votes` are short-lived
//! two-agent-agreement artifacts with their own TTL. `fills`, `positions`,
//! and `ledger` are the aggregates/audit trail this crate keeps forever —
//! nothing here ever prunes those.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};

use crate::error::StorageResult;
use crate::schema::{SIGNALS, VOTES};
use crate::signals::PersistedSignal;
use crate::votes::VoteRecord;
use crate::Db;

/// Delete persisted signals recorded strictly before `cutoff`. Returns
/// how many rows were removed.
pub fn prune_signals_before(db: &Db, cutoff: DateTime<Utc>) -> StorageResult<usize> {
    let keys_to_delete = {
        let read_txn = db.database.begin_read()?;
        let mut keys = Vec::new();
        match read_txn.open_table(SIGNALS) {
            Ok(table) => {
                for item in table.iter()? {
                    let (key, value) = item?;
                    let persisted: PersistedSignal = serde_json::from_slice(value.value())?;
                    if persisted.recorded_at < cutoff {
                        keys.push(key.value().to_string());
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(other) => return Err(other.into()),
        }
        keys
    };
    if keys_to_delete.is_empty() {
        return Ok(0);
    }
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(SIGNALS)?;
        for key in &keys_to_delete {
            table.remove(key.as_str())?;
        }
    }
    write_txn.commit()?;
    tracing::info!(
        count = keys_to_delete.len(),
        "storage: pruned expired signals"
    );
    Ok(keys_to_delete.len())
}

/// Delete vote records whose TTL (`expires_at`) has already passed as of
/// `now`. Returns how many rows were removed.
pub fn prune_expired_votes(db: &Db, now: DateTime<Utc>) -> StorageResult<usize> {
    let keys_to_delete = {
        let read_txn = db.database.begin_read()?;
        let mut keys = Vec::new();
        match read_txn.open_table(VOTES) {
            Ok(table) => {
                for item in table.iter()? {
                    let (key, value) = item?;
                    let record: VoteRecord = serde_json::from_slice(value.value())?;
                    if record.is_expired(now) {
                        keys.push(key.value().to_string());
                    }
                }
            }
            Err(redb::TableError::TableDoesNotExist(_)) => {}
            Err(other) => return Err(other.into()),
        }
        keys
    };
    if keys_to_delete.is_empty() {
        return Ok(0);
    }
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(VOTES)?;
        for key in &keys_to_delete {
            table.remove(key.as_str())?;
        }
    }
    write_txn.commit()?;
    tracing::info!(
        count = keys_to_delete.len(),
        "storage: pruned expired votes"
    );
    Ok(keys_to_delete.len())
}
