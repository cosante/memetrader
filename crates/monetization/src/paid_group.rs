//! Paid group module. Other people's money. Disabled by default
//! (`policy::MonetizationFlags::paid_groups_enabled`).

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationResult};

pub struct PaidGroupHandler;

impl LineHandler for PaidGroupHandler {
    fn line(&self) -> Line {
        Line::PaidGroups
    }
}

/// Records one period's paid-group revenue. Refuses
/// (`MonetizationError::LineDisabled`) unless `flags.paid_groups_enabled`
/// is `true` — see `tests/disabled_cannot_enable.rs`.
pub fn propose_paid_group_revenue(
    ledger: &dyn Ledger,
    flags: &policy::MonetizationFlags,
    amount_usd_micros: types::UsdMicros,
) -> MonetizationResult<LedgerEntry> {
    ledger.record_expected(Line::PaidGroups, amount_usd_micros, flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn disabled_by_default() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("paid_group.redb")).unwrap();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        let err = propose_paid_group_revenue(&ledger, &flags, types::UsdMicros(1)).unwrap_err();
        assert!(matches!(
            err,
            crate::MonetizationError::LineDisabled(Line::PaidGroups)
        ));
    }

    #[test]
    fn recorded_once_the_owner_turns_it_on() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("paid_group.redb")).unwrap();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags {
            paid_groups_enabled: true,
            ..Default::default()
        };
        assert!(propose_paid_group_revenue(&ledger, &flags, types::UsdMicros(1)).is_ok());
    }
}
