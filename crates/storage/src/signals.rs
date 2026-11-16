//! Persisted scored signals with untrusted-text fences. A [`types::ScoredSignal`]
//! itself is already vetted (score + structured [`types::Explainable`]
//! reason, no raw payload) — but the evidence an alpha source scored
//! *from* (a scraped post, an API response body) is exactly the kind of
//! content plan §19 (agent interface safety) says must never be treated
//! as an instruction. This module keeps that raw evidence, when a caller
//! chooses to keep it for audit, wrapped in [`types::Untrusted`] even at
//! rest, so nothing downstream can "forget" it is untrusted just because
//! it came out of storage instead of off the wire.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::SIGNALS;
use crate::Db;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedSignal {
    pub signal: types::ScoredSignal,
    pub raw_evidence: Option<types::Untrusted<String>>,
    pub recorded_at: DateTime<Utc>,
}

fn key_for(recorded_at: DateTime<Utc>) -> String {
    format!(
        "{:020}#{}",
        recorded_at.timestamp_millis().max(0),
        uuid::Uuid::new_v4()
    )
}

pub(crate) fn persist(
    db: &Db,
    signal: &types::ScoredSignal,
    raw_evidence: Option<types::Untrusted<String>>,
) -> StorageResult<()> {
    let persisted = PersistedSignal {
        signal: signal.clone(),
        raw_evidence,
        recorded_at: Utc::now(),
    };
    let key = key_for(persisted.recorded_at);
    let bytes = serde_json::to_vec(&persisted)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(SIGNALS)?;
        table.insert(key.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(mint = %signal.mint, alpha_id = %signal.alpha_id, "storage: signal persisted");
    Ok(())
}

pub(crate) fn recent(db: &Db, limit: usize) -> StorageResult<Vec<types::ScoredSignal>> {
    let persisted = all_persisted(db)?;
    let mut signals: Vec<types::ScoredSignal> = persisted.into_iter().map(|p| p.signal).collect();
    signals.sort_by_key(|s| std::cmp::Reverse(s.scored_at));
    signals.truncate(limit);
    Ok(signals)
}

pub(crate) fn all_persisted(db: &Db) -> StorageResult<Vec<PersistedSignal>> {
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(SIGNALS) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let persisted: PersistedSignal = serde_json::from_slice(value.value())?;
                out.push(persisted);
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    Ok(out)
}
