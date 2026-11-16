//! Position snapshots and history. `positions` (the future crate) owns
//! the mark-to-market/fill-application engine; this module only persists
//! the [`types::Position`] states that engine produces, one snapshot per
//! write, so the full history of a position's size/avg-price changes is
//! queryable later.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::POSITIONS;
use crate::Db;

/// One point-in-time snapshot of a [`types::Position`], with the wall
/// clock time the snapshot was recorded (distinct from the position's own
/// `opened_at`/`closed_at`, which do not change on every snapshot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionSnapshot {
    pub position: types::Position,
    pub recorded_at: DateTime<Utc>,
}

fn key_for(position_id: types::PositionId, recorded_at: DateTime<Utc>) -> String {
    // Millisecond timestamp first so lexicographic byte order on the key
    // also sorts chronologically within one position's snapshots; the
    // uuid suffix keeps the key unique even if two snapshots land in the
    // same millisecond.
    format!(
        "{}#{:020}#{}",
        position_id.0,
        recorded_at.timestamp_millis().max(0),
        uuid::Uuid::new_v4()
    )
}

pub(crate) fn put_snapshot(db: &Db, position: &types::Position) -> StorageResult<()> {
    let snapshot = PositionSnapshot {
        position: position.clone(),
        recorded_at: Utc::now(),
    };
    let key = key_for(position.id, snapshot.recorded_at);
    let bytes = serde_json::to_vec(&snapshot)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(POSITIONS)?;
        table.insert(key.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(position_id = %position.id.0, "storage: position snapshot recorded");
    Ok(())
}

pub(crate) fn history(
    db: &Db,
    position_id: types::PositionId,
) -> StorageResult<Vec<PositionSnapshot>> {
    let prefix = format!("{}#", position_id.0);
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(POSITIONS) {
        Ok(table) => {
            for item in table.iter()? {
                let (key, value) = item?;
                if key.value().starts_with(&prefix) {
                    let snapshot: PositionSnapshot = serde_json::from_slice(value.value())?;
                    out.push(snapshot);
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    out.sort_by_key(|s| s.recorded_at);
    Ok(out)
}
