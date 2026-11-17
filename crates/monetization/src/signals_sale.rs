//! Paid data/signal access. Other people's money. Disabled by default
//! (`policy::MonetizationFlags::data_signal_sales_enabled`).

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationResult};

pub struct SignalsSaleHandler;

impl LineHandler for SignalsSaleHandler {
    fn line(&self) -> Line {
        Line::SignalsSale
    }
}

/// Records one period's paid signal-access revenue. Refuses
/// (`MonetizationError::LineDisabled`) unless
/// `flags.data_signal_sales_enabled` is `true`.
pub fn propose_signals_sale_revenue(
    ledger: &dyn Ledger,
    flags: &policy::MonetizationFlags,
    amount_usd_micros: types::UsdMicros,
) -> MonetizationResult<LedgerEntry> {
    ledger.record_expected(Line::SignalsSale, amount_usd_micros, flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn disabled_by_default() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("signals_sale.redb")).unwrap();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        let err = propose_signals_sale_revenue(&ledger, &flags, types::UsdMicros(1)).unwrap_err();
        assert!(matches!(
            err,
            crate::MonetizationError::LineDisabled(Line::SignalsSale)
        ));
    }

    #[test]
    fn recorded_once_the_owner_turns_it_on() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("signals_sale.redb")).unwrap();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags {
            data_signal_sales_enabled: true,
            ..Default::default()
        };
        assert!(propose_signals_sale_revenue(&ledger, &flags, types::UsdMicros(1)).is_ok());
    }
}
