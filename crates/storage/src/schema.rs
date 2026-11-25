//! Logical collections this crate persists, keyed by stable string ids
//! and stored as JSON bytes so every record keeps `serde`'s normal
//! derive-based (de)serialization instead of a bespoke binary codec.
//!
//! `reports` is the one collection with no dedicated `src/<name>.rs` file
//! in the FP-07 file tree: it is small and owned directly here, next to
//! the [`ReportRow`] type it stores, and is also the collection the
//! optional `sqlite_backend` exports into for ad-hoc SQL.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::Db;

/// Current on-disk schema version this binary expects. Bump alongside a
/// new entry in `migrate`'s migration list whenever a collection's shape
/// changes in a way that needs a real migration step.
pub const SCHEMA_VERSION: u64 = 2;

pub(crate) const FILLS: TableDefinition<&str, &[u8]> = TableDefinition::new("fills");
pub(crate) const POSITIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("positions");
pub(crate) const VOTES: TableDefinition<&str, &[u8]> = TableDefinition::new("votes");
pub(crate) const LEDGER: TableDefinition<&str, &[u8]> = TableDefinition::new("ledger");
pub(crate) const SIGNALS: TableDefinition<&str, &[u8]> = TableDefinition::new("signals");
pub(crate) const REPORTS: TableDefinition<&str, &[u8]> = TableDefinition::new("reports");
pub(crate) const IDEMPOTENCY: TableDefinition<&str, &[u8]> = TableDefinition::new("idempotency");
/// One scalar collection: the live portfolio's own persisted state
/// (today, just `cash_usd_micros`, keyed by `portfolio::CASH_KEY`) — the
/// other half of `positions`'s own snapshot table. Added 2026-11-25 so a
/// fresh process reading the same store after a `paper --live` run picks
/// up the real ending cash instead of resetting to a hardcoded default.
pub(crate) const PORTFOLIO: TableDefinition<&str, &[u8]> = TableDefinition::new("portfolio");
pub(crate) const MIGRATIONS: TableDefinition<u64, &str> = TableDefinition::new("__migrations");

/// Every logical table name, used by `redb_backend::RedbTx`'s name-based
/// dispatch and by tests asserting every collection exists post-migration.
pub(crate) const ALL_TABLE_NAMES: &[&str] = &[
    "fills",
    "positions",
    "votes",
    "ledger",
    "signals",
    "reports",
    "idempotency",
    "portfolio",
];

/// One materialized reporting row: a denormalized, query-friendly summary
/// written by a future `report`/`promote` crate, read either straight out
/// of redb or exported into the optional sqlite backend for ad-hoc SQL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportRow {
    pub id: String,
    pub kind: String,
    pub generated_at: DateTime<Utc>,
    pub summary: String,
    pub value_usd_micros: i64,
}

pub(crate) fn put_report(db: &Db, row: &ReportRow) -> StorageResult<()> {
    let bytes = serde_json::to_vec(row)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(REPORTS)?;
        table.insert(row.id.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    Ok(())
}

pub(crate) fn reports_since(db: &Db, since: DateTime<Utc>) -> StorageResult<Vec<ReportRow>> {
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(REPORTS) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let row: ReportRow = serde_json::from_slice(value.value())?;
                if row.generated_at >= since {
                    out.push(row);
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    out.sort_by_key(|r| r.generated_at);
    Ok(out)
}
