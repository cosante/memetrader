//! Append and query fills and failed-send costs. Both share one table
//! (`fills`) because they are the two ways an intent's execution attempt
//! ends: it fills (even partially) or it burns cost without filling.
//! Keeping them in one append-only, per-intent-queryable collection is
//! what lets `report`/`promote` reconstruct "what did this intent really
//! cost" later without joining two stores.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::FILLS;
use crate::Db;

/// Either side of one intent-execution outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FillEntryKind {
    Fill(types::Fill),
    FailedCost(types::FailedTxCost),
}

/// One persisted row in the `fills` collection. `id` is unique per row
/// (several fills/costs can share an `intent_id` for partial fills or
/// repeated send attempts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FillRecord {
    pub id: String,
    pub intent_id: String,
    pub kind: FillEntryKind,
    pub recorded_at: DateTime<Utc>,
}

impl FillRecord {
    pub fn from_fill(fill: types::Fill) -> Self {
        let intent_id = fill.intent_id.to_string();
        let recorded_at = fill.filled_at;
        let id = format!("fill:{intent_id}:{}", uuid::Uuid::new_v4());
        Self {
            id,
            intent_id,
            recorded_at,
            kind: FillEntryKind::Fill(fill),
        }
    }

    pub fn from_failed_cost(cost: types::FailedTxCost) -> Self {
        let intent_id = cost.intent_id.to_string();
        let recorded_at = cost.occurred_at;
        let id = format!("cost:{intent_id}:{}", uuid::Uuid::new_v4());
        Self {
            id,
            intent_id,
            recorded_at,
            kind: FillEntryKind::FailedCost(cost),
        }
    }
}

pub(crate) fn append(db: &Db, record: &FillRecord) -> StorageResult<()> {
    let bytes = serde_json::to_vec(record)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(FILLS)?;
        table.insert(record.id.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(intent_id = %record.intent_id, id = %record.id, "storage: fill/cost appended");
    Ok(())
}

pub(crate) fn for_intent(db: &Db, intent_id: &str) -> StorageResult<Vec<FillRecord>> {
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(FILLS) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let record: FillRecord = serde_json::from_slice(value.value())?;
                if record.intent_id == intent_id {
                    out.push(record);
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    out.sort_by_key(|r| r.recorded_at);
    Ok(out)
}
