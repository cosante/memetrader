//! The `Store`/`Tx` trait implementations backed by `redb`, the default
//! local single-owner embedded engine. Every other collection file
//! (`fills`, `positions`, `votes`, `ledger`, `signals`, `idempotency`,
//! plus `reports` in `schema`) implements its own reads/writes directly
//! against [`Db`]; this file wires those into the public [`Store`] trait
//! and provides the raw table-by-name [`Tx`] used for atomic
//! multi-collection writes (e.g. "cast a vote and append a ledger row in
//! one commit").

use chrono::{DateTime, Utc};
#[cfg(test)]
use redb::ReadableDatabase;
use redb::{ReadableTable, WriteTransaction};

use crate::error::{StorageError, StorageResult};
use crate::fills::FillRecord;
use crate::idempotency::IdempotencyOutcome;
use crate::ledger::LedgerRow;
use crate::positions::{PositionAccounting, PositionSnapshot};
use crate::schema::{
    ReportRow, ALL_TABLE_NAMES, FILLS, IDEMPOTENCY, LEDGER, PORTFOLIO, POSITIONS, REPORTS, SIGNALS,
    VOTES,
};
use crate::votes::VoteRecord;
use crate::{
    fills, idempotency, ledger, portfolio, positions, schema, signals, votes, Db, Store, Tx,
};

impl Store for Db {
    fn append_fill(&self, fill: &types::Fill) -> StorageResult<()> {
        fills::append(self, &FillRecord::from_fill(fill.clone()))
    }

    fn fills_for_intent(&self, intent_id: &str) -> StorageResult<Vec<FillRecord>> {
        fills::for_intent(self, intent_id)
    }

    fn record_failed_tx_cost(&self, cost: &types::FailedTxCost) -> StorageResult<()> {
        fills::append(self, &FillRecord::from_failed_cost(cost.clone()))
    }

    fn put_position_snapshot(
        &self,
        position: &types::Position,
        accounting: PositionAccounting,
    ) -> StorageResult<()> {
        positions::put_snapshot(self, position, accounting)
    }

    fn position_history(
        &self,
        position_id: types::PositionId,
    ) -> StorageResult<Vec<PositionSnapshot>> {
        positions::history(self, position_id)
    }

    fn latest_position_snapshots(&self) -> StorageResult<Vec<PositionSnapshot>> {
        positions::latest_all(self)
    }

    fn set_portfolio_cash(&self, cash_usd_micros: types::UsdMicros) -> StorageResult<()> {
        portfolio::set_cash(self, cash_usd_micros)
    }

    fn portfolio_cash(&self) -> StorageResult<Option<types::UsdMicros>> {
        portfolio::get_cash(self)
    }

    fn cast_vote(&self, vote: &VoteRecord) -> StorageResult<()> {
        votes::cast(self, vote)
    }

    fn active_votes(&self, now: DateTime<Utc>) -> StorageResult<Vec<VoteRecord>> {
        votes::active(self, now)
    }

    fn append_ledger_row(&self, row: &LedgerRow) -> StorageResult<()> {
        ledger::append(self, row)
    }

    fn ledger_rows_since(&self, since: DateTime<Utc>) -> StorageResult<Vec<LedgerRow>> {
        ledger::since(self, since)
    }

    fn persist_signal(&self, signal: &types::ScoredSignal) -> StorageResult<()> {
        signals::persist(self, signal, None)
    }

    fn persist_signal_with_evidence(
        &self,
        signal: &types::ScoredSignal,
        raw_evidence: types::Untrusted<String>,
    ) -> StorageResult<()> {
        signals::persist(self, signal, Some(raw_evidence))
    }

    fn recent_signals(&self, limit: usize) -> StorageResult<Vec<types::ScoredSignal>> {
        signals::recent(self, limit)
    }

    fn claim_idempotency_key(
        &self,
        key: &types::IdempotencyKey,
    ) -> StorageResult<IdempotencyOutcome> {
        idempotency::claim(self, key)
    }

    fn put_report(&self, row: &ReportRow) -> StorageResult<()> {
        schema::put_report(self, row)
    }

    fn reports_since(&self, since: DateTime<Utc>) -> StorageResult<Vec<ReportRow>> {
        schema::reports_since(self, since)
    }

    fn transaction(
        &self,
        f: &mut dyn FnMut(&mut dyn Tx) -> StorageResult<()>,
    ) -> StorageResult<()> {
        let write_txn = self.database.begin_write()?;
        {
            let mut tx = RedbTx { inner: &write_txn };
            f(&mut tx)?;
        }
        write_txn.commit()?;
        Ok(())
    }
}

/// Table-name-dispatched transaction handle. Object-safe (no generics)
/// so dependents can hold `&mut dyn Tx` without knowing redb exists.
pub(crate) struct RedbTx<'a> {
    inner: &'a WriteTransaction,
}

fn read_raw(
    txn: &WriteTransaction,
    def: redb::TableDefinition<&str, &[u8]>,
    key: &str,
) -> StorageResult<Option<Vec<u8>>> {
    let table = txn.open_table(def)?;
    let value = table.get(key)?.map(|guard| guard.value().to_vec());
    Ok(value)
}

/// Shared "is this one of our seven real collections" guard, checked
/// against [`ALL_TABLE_NAMES`] before every raw dispatch below so an
/// unknown table name is rejected consistently (and that table-name list
/// stays a real, checked contract rather than a comment nobody enforces).
fn ensure_known_table(table: &str) -> StorageResult<()> {
    if ALL_TABLE_NAMES.contains(&table) {
        Ok(())
    } else {
        Err(StorageError::UnknownTable(table.to_string()))
    }
}

impl Tx for RedbTx<'_> {
    fn put_raw(&mut self, table: &str, key: &str, value: &[u8]) -> StorageResult<()> {
        ensure_known_table(table)?;
        match table {
            "fills" => {
                self.inner.open_table(FILLS)?.insert(key, value)?;
            }
            "positions" => {
                self.inner.open_table(POSITIONS)?.insert(key, value)?;
            }
            "votes" => {
                self.inner.open_table(VOTES)?.insert(key, value)?;
            }
            "ledger" => {
                self.inner.open_table(LEDGER)?.insert(key, value)?;
            }
            "signals" => {
                self.inner.open_table(SIGNALS)?.insert(key, value)?;
            }
            "reports" => {
                self.inner.open_table(REPORTS)?.insert(key, value)?;
            }
            "idempotency" => {
                self.inner.open_table(IDEMPOTENCY)?.insert(key, value)?;
            }
            "portfolio" => {
                self.inner.open_table(PORTFOLIO)?.insert(key, value)?;
            }
            other => return Err(StorageError::UnknownTable(other.to_string())),
        }
        Ok(())
    }

    fn get_raw(&mut self, table: &str, key: &str) -> StorageResult<Option<Vec<u8>>> {
        ensure_known_table(table)?;
        match table {
            "fills" => read_raw(self.inner, FILLS, key),
            "positions" => read_raw(self.inner, POSITIONS, key),
            "votes" => read_raw(self.inner, VOTES, key),
            "ledger" => read_raw(self.inner, LEDGER, key),
            "signals" => read_raw(self.inner, SIGNALS, key),
            "reports" => read_raw(self.inner, REPORTS, key),
            "idempotency" => read_raw(self.inner, IDEMPOTENCY, key),
            "portfolio" => read_raw(self.inner, PORTFOLIO, key),
            other => Err(StorageError::UnknownTable(other.to_string())),
        }
    }

    fn delete_raw(&mut self, table: &str, key: &str) -> StorageResult<()> {
        ensure_known_table(table)?;
        match table {
            "fills" => {
                self.inner.open_table(FILLS)?.remove(key)?;
            }
            "positions" => {
                self.inner.open_table(POSITIONS)?.remove(key)?;
            }
            "votes" => {
                self.inner.open_table(VOTES)?.remove(key)?;
            }
            "ledger" => {
                self.inner.open_table(LEDGER)?.remove(key)?;
            }
            "signals" => {
                self.inner.open_table(SIGNALS)?.remove(key)?;
            }
            "reports" => {
                self.inner.open_table(REPORTS)?.remove(key)?;
            }
            "idempotency" => {
                self.inner.open_table(IDEMPOTENCY)?.remove(key)?;
            }
            "portfolio" => {
                self.inner.open_table(PORTFOLIO)?.remove(key)?;
            }
            other => return Err(StorageError::UnknownTable(other.to_string())),
        }
        Ok(())
    }
}

/// Read-only helper over the same table-name dispatch as [`RedbTx`], used
/// by tests to assert what a `transaction()` call actually committed
/// (or, for the abort test, deliberately did not). Test-only: production
/// code reads through the typed per-collection helpers instead.
#[cfg(test)]
pub(crate) fn get_raw_committed(db: &Db, table: &str, key: &str) -> StorageResult<Option<Vec<u8>>> {
    let read_txn = db.database.begin_read()?;
    match table {
        "fills" => read_raw_ro(&read_txn, FILLS, key),
        "positions" => read_raw_ro(&read_txn, POSITIONS, key),
        "votes" => read_raw_ro(&read_txn, VOTES, key),
        "ledger" => read_raw_ro(&read_txn, LEDGER, key),
        "signals" => read_raw_ro(&read_txn, SIGNALS, key),
        "reports" => read_raw_ro(&read_txn, REPORTS, key),
        "idempotency" => read_raw_ro(&read_txn, IDEMPOTENCY, key),
        "portfolio" => read_raw_ro(&read_txn, PORTFOLIO, key),
        other => Err(StorageError::UnknownTable(other.to_string())),
    }
}

#[cfg(test)]
fn read_raw_ro(
    txn: &redb::ReadTransaction,
    def: redb::TableDefinition<&str, &[u8]>,
    key: &str,
) -> StorageResult<Option<Vec<u8>>> {
    match txn.open_table(def) {
        Ok(table) => {
            let value = table.get(key)?.map(|guard| guard.value().to_vec());
            Ok(value)
        }
        Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::ALL_TABLE_NAMES;

    #[test]
    fn transaction_writes_two_tables_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("tx.redb")).unwrap();

        db.transaction(&mut |tx: &mut dyn Tx| {
            tx.put_raw("ledger", "row-1", b"hello-ledger")?;
            tx.put_raw("votes", "vote-1", b"hello-vote")?;
            Ok(())
        })
        .unwrap();

        let got_ledger = get_raw_committed(&db, "ledger", "row-1")
            .unwrap()
            .expect("ledger row should be committed");
        let got_vote = get_raw_committed(&db, "votes", "vote-1")
            .unwrap()
            .expect("vote row should be committed");
        assert_eq!(got_ledger, b"hello-ledger");
        assert_eq!(got_vote, b"hello-vote");
    }

    #[test]
    fn transaction_rolls_back_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("tx-abort.redb")).unwrap();

        let result = db.transaction(&mut |tx: &mut dyn Tx| {
            tx.put_raw("ledger", "row-abort", b"should-not-stick")?;
            Err(StorageError::UnknownTable("force-abort".to_string()))
        });
        assert!(result.is_err());

        let got = get_raw_committed(&db, "ledger", "row-abort").unwrap();
        assert!(got.is_none(), "aborted transaction must not persist writes");
    }

    #[test]
    fn unknown_table_name_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("unknown.redb")).unwrap();
        let result =
            db.transaction(&mut |tx: &mut dyn Tx| tx.put_raw("not-a-real-table", "k", b"v"));
        assert!(matches!(result, Err(StorageError::UnknownTable(_))));
    }

    #[test]
    fn all_table_names_are_dispatchable() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("dispatch.redb")).unwrap();
        for name in ALL_TABLE_NAMES {
            db.transaction(&mut |tx: &mut dyn Tx| tx.put_raw(name, "k", b"v"))
                .unwrap_or_else(|e| panic!("table {name} should be dispatchable: {e}"));
        }
    }
}
