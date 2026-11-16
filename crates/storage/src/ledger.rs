//! Monetization ledger rows (expected vs booked). Per `DECISIONS.md`
//! item 7 (the full monetization map: trading P&L, creator fees,
//! referrals, paid lines gated by policy, ...), every revenue/cost line
//! this workspace produces gets one row here so `report` can reconcile
//! what a strategy/feature *expected* to earn against what actually
//! landed, long after the originating fill or event is gone.

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::LEDGER;
use crate::Db;

/// One monetization-ledger line, e.g. `"trading_pnl"`, `"creator_fees"`,
/// `"referrals"`, `"signal_access"`. `booked_usd_micros` starts `None`
/// (expected only) and is filled in once the real amount is confirmed
/// (a fill lands, a payout posts, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerRow {
    pub id: String,
    pub line: String,
    pub expected_usd_micros: types::UsdMicros,
    pub booked_usd_micros: Option<types::UsdMicros>,
    pub recorded_at: DateTime<Utc>,
}

impl LedgerRow {
    pub fn new_expected(line: impl Into<String>, expected_usd_micros: types::UsdMicros) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            line: line.into(),
            expected_usd_micros,
            booked_usd_micros: None,
            recorded_at: Utc::now(),
        }
    }
}

pub(crate) fn append(db: &Db, row: &LedgerRow) -> StorageResult<()> {
    let bytes = serde_json::to_vec(row)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(LEDGER)?;
        table.insert(row.id.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(line = %row.line, id = %row.id, "storage: ledger row appended");
    Ok(())
}

pub(crate) fn since(db: &Db, since: DateTime<Utc>) -> StorageResult<Vec<LedgerRow>> {
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(LEDGER) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let row: LedgerRow = serde_json::from_slice(value.value())?;
                if row.recorded_at >= since {
                    out.push(row);
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    out.sort_by_key(|r| r.recorded_at);
    Ok(out)
}
