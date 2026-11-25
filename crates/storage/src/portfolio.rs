//! The one piece of portfolio state this crate persists: the live
//! cash balance, keyed under a single fixed key so it behaves as a
//! scalar register rather than a growing collection. The other half of
//! a portfolio's state — open positions — already persists through
//! `positions.rs`'s own snapshot table; this module exists because
//! `portfolio::DefaultPortfolio` otherwise has nowhere to put its own
//! `cash_usd_micros` across a process restart, which was exactly the
//! real gap `plans/memetrader.md`'s 2026-11-25 entry traced `/pnl`/
//! `/positions` always reading `$0`/empty back to.

use redb::ReadableDatabase;

use crate::error::StorageResult;
use crate::schema::PORTFOLIO;
use crate::Db;

pub(crate) const CASH_KEY: &str = "cash_usd_micros";

pub(crate) fn set_cash(db: &Db, cash_usd_micros: types::UsdMicros) -> StorageResult<()> {
    let bytes = serde_json::to_vec(&cash_usd_micros)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(PORTFOLIO)?;
        table.insert(CASH_KEY, bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(
        cash_usd_micros = cash_usd_micros.0,
        "storage: portfolio cash persisted"
    );
    Ok(())
}

pub(crate) fn get_cash(db: &Db) -> StorageResult<Option<types::UsdMicros>> {
    let read_txn = db.database.begin_read()?;
    match read_txn.open_table(PORTFOLIO) {
        Ok(table) => match table.get(CASH_KEY)? {
            Some(guard) => {
                let cash: types::UsdMicros = serde_json::from_slice(guard.value())?;
                Ok(Some(cash))
            }
            None => Ok(None),
        },
        Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_store_has_no_cash_recorded_yet() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("fresh.redb")).unwrap();
        assert_eq!(get_cash(&db).unwrap(), None);
    }

    #[test]
    fn set_then_get_round_trips_the_real_balance() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("cash.redb")).unwrap();
        set_cash(&db, types::UsdMicros::from_usd(942.17).unwrap()).unwrap();
        assert_eq!(
            get_cash(&db).unwrap(),
            Some(types::UsdMicros::from_usd(942.17).unwrap())
        );
    }

    #[test]
    fn a_later_set_overwrites_the_earlier_balance() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::open(dir.path().join("overwrite.redb")).unwrap();
        set_cash(&db, types::UsdMicros::from_usd(1_000.0).unwrap()).unwrap();
        set_cash(&db, types::UsdMicros::from_usd(-63.6).unwrap()).unwrap();
        assert_eq!(
            get_cash(&db).unwrap(),
            Some(types::UsdMicros::from_usd(-63.6).unwrap())
        );
    }
}
