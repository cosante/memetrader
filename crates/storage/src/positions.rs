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
///
/// `realized_usd_micros`/`fees_usd_micros`/`tips_usd_micros` were added
/// 2026-11-25 alongside `positions::PositionManager`'s first real write
/// caller (`cli`'s `paper --live`) — a snapshot without them (`#[serde(
/// default)]`, so any snapshot written before this change still decodes)
/// only carries the bare [`types::Position`], which is enough to show
/// size/avg-price but not a reopened process's own accumulated P&L for
/// that position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionSnapshot {
    pub position: types::Position,
    #[serde(default)]
    pub realized_usd_micros: types::UsdMicros,
    #[serde(default)]
    pub fees_usd_micros: types::UsdMicros,
    #[serde(default)]
    pub tips_usd_micros: types::UsdMicros,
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

/// Every accounting figure a snapshot carries alongside the bare
/// [`types::Position`] — `positions::ManagedPosition`'s own three money
/// fields, passed in by name rather than by taking the whole
/// `ManagedPosition` type directly (this crate does not, and must not,
/// depend on `positions` — that dependency already runs the other way).
#[derive(Debug, Clone, Copy, Default)]
pub struct PositionAccounting {
    pub realized_usd_micros: types::UsdMicros,
    pub fees_usd_micros: types::UsdMicros,
    pub tips_usd_micros: types::UsdMicros,
}

pub(crate) fn put_snapshot(
    db: &Db,
    position: &types::Position,
    accounting: PositionAccounting,
) -> StorageResult<()> {
    let snapshot = PositionSnapshot {
        position: position.clone(),
        realized_usd_micros: accounting.realized_usd_micros,
        fees_usd_micros: accounting.fees_usd_micros,
        tips_usd_micros: accounting.tips_usd_micros,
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

/// The most recent snapshot for every distinct position id this store
/// has ever recorded — one entry per position, regardless of how many
/// snapshots that position accumulated. Used to rebuild an in-memory
/// `positions::PositionBook` on process startup from whatever the last
/// process left on disk (see `positions::DefaultPositionManager::
/// with_store`), rather than starting every fresh process from an empty
/// book.
pub(crate) fn latest_all(db: &Db) -> StorageResult<Vec<PositionSnapshot>> {
    let read_txn = db.database.begin_read()?;
    let mut latest: std::collections::HashMap<types::PositionId, PositionSnapshot> =
        std::collections::HashMap::new();
    match read_txn.open_table(POSITIONS) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let snapshot: PositionSnapshot = serde_json::from_slice(value.value())?;
                match latest.get(&snapshot.position.id) {
                    Some(existing) if existing.recorded_at >= snapshot.recorded_at => {}
                    _ => {
                        latest.insert(snapshot.position.id, snapshot);
                    }
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    let mut out: Vec<PositionSnapshot> = latest.into_values().collect();
    out.sort_by_key(|s| s.recorded_at);
    Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;
    use solana_pubkey::Pubkey;
    use types::{Mint, Side, TokenProgramKind, Venue};

    fn fixture_position() -> types::Position {
        types::Position {
            id: types::PositionId::new(),
            venue: Venue::Pump,
            mint: Some(Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)),
            symbol: None,
            side: Side::Buy,
            size_token_amount: 1_000,
            avg_entry_price_usd_micros: types::UsdMicros::from_usd(1.0).unwrap(),
            opened_at: Utc::now(),
            closed_at: None,
        }
    }

    #[test]
    fn put_snapshot_round_trips_the_accounting_fields() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("snap.redb")).unwrap();
        let position = fixture_position();
        let accounting = PositionAccounting {
            realized_usd_micros: types::UsdMicros::from_usd(12.5).unwrap(),
            fees_usd_micros: types::UsdMicros::from_usd(1.1).unwrap(),
            tips_usd_micros: types::UsdMicros::from_usd(0.2).unwrap(),
        };
        put_snapshot(&db, &position, accounting).unwrap();
        let history = history(&db, position.id).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(
            history[0].realized_usd_micros,
            types::UsdMicros::from_usd(12.5).unwrap()
        );
        assert_eq!(
            history[0].fees_usd_micros,
            types::UsdMicros::from_usd(1.1).unwrap()
        );
    }

    #[test]
    fn an_old_snapshot_with_no_accounting_fields_still_decodes_as_zero() {
        // Simulates a snapshot written before 2026-11-25's accounting
        // fields existed: the JSON object has only `position` and
        // `recorded_at`.
        let position = fixture_position();
        let old_json = serde_json::json!({
            "position": position,
            "recorded_at": Utc::now(),
        });
        let decoded: PositionSnapshot = serde_json::from_value(old_json).unwrap();
        assert_eq!(decoded.realized_usd_micros, types::UsdMicros::ZERO);
        assert_eq!(decoded.fees_usd_micros, types::UsdMicros::ZERO);
        assert_eq!(decoded.tips_usd_micros, types::UsdMicros::ZERO);
    }

    #[test]
    fn latest_all_returns_one_entry_per_position_id_at_its_newest_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("latest.redb")).unwrap();
        let mut position = fixture_position();

        put_snapshot(&db, &position, PositionAccounting::default()).unwrap();
        position.size_token_amount = 2_000;
        put_snapshot(&db, &position, PositionAccounting::default()).unwrap();

        let other = fixture_position();
        put_snapshot(&db, &other, PositionAccounting::default()).unwrap();

        let latest = latest_all(&db).unwrap();
        assert_eq!(latest.len(), 2);
        let this_one = latest
            .iter()
            .find(|s| s.position.id == position.id)
            .unwrap();
        assert_eq!(this_one.position.size_token_amount, 2_000);
    }

    #[test]
    fn latest_all_on_an_empty_store_is_an_empty_vec_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("empty.redb")).unwrap();
        assert!(latest_all(&db).unwrap().is_empty());
    }
}
