//! Trading P&L hook from fills. A fill is a fact that already happened
//! — there is nothing "expected" about it once it lands — so this
//! module records and books it in the same call, unlike every other
//! line in this crate.

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationResult};

pub struct TradingPnlHandler;

impl LineHandler for TradingPnlHandler {
    fn line(&self) -> Line {
        Line::TradingPnl
    }
}

/// Books one realized fill's USD value directly — `Line::TradingPnl`
/// is never flag-gated (see `lines::Line::is_enabled`), so this never
/// returns `MonetizationError::LineDisabled`.
pub fn record_fill(
    ledger: &dyn Ledger,
    realized_usd_micros: types::UsdMicros,
) -> MonetizationResult<LedgerEntry> {
    let flags = policy::MonetizationFlags::default();
    let entry = ledger.record_expected(Line::TradingPnl, realized_usd_micros, &flags)?;
    ledger.book(&entry, realized_usd_micros)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("trading.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn a_fill_is_recorded_and_booked_in_one_call() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let booked = record_fill(&ledger, types::UsdMicros(4_200_000)).unwrap();
        assert_eq!(booked.booked_usd_micros, Some(types::UsdMicros(4_200_000)));
    }

    #[test]
    fn a_negative_fill_books_a_real_loss_not_a_clamped_zero() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let booked = record_fill(&ledger, types::UsdMicros(-1_500_000)).unwrap();
        assert_eq!(booked.booked_usd_micros, Some(types::UsdMicros(-1_500_000)));
    }
}
