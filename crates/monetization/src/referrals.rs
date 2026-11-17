//! Expected vs booked referral share. Per `::referrals::RateSource`'s
//! own rule ("official venue pages win"), a rate this crate has not
//! independently confirmed may still be recorded as an *expected*
//! figure (so the researcher's best guess stays visible in a report),
//! but [`book_referral`] refuses outright to confirm it as real cash
//! unless the rate's source is
//! [`::referrals::RateSource::Official`].
//!
//! Named `referrals` to match FP-29's own file tree; disambiguated
//! from the workspace `referrals` crate dependency by always writing
//! `::referrals::...` (crate-root-qualified) for the external type.

use crate::cosante_isolation::guard_against_cosante_storefront;
use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationResult};

pub struct ReferralsHandler;

impl LineHandler for ReferralsHandler {
    fn line(&self) -> Line {
        Line::Referrals
    }
}

/// Computes `referred_volume_usd_micros * rate.referrer_share_bps /
/// 10_000` and records it as an expected figure — regardless of
/// `rate.source`, so an unofficial researcher's best-guess rate stays
/// visible (never silently dropped) — unless `rate` has no published
/// figure at all (`None`), or `source_context` would attribute this to
/// Cosante (see [`guard_against_cosante_storefront`]).
pub fn record_referral_expected(
    ledger: &dyn Ledger,
    rate: &::referrals::Rate,
    referred_volume_usd_micros: i64,
    source_context: &str,
) -> MonetizationResult<Option<LedgerEntry>> {
    guard_against_cosante_storefront(Line::Referrals, source_context)?;

    let Some(bps) = rate.referrer_share_bps else {
        return Ok(None);
    };
    let expected = referred_volume_usd_micros * bps as i64 / 10_000;
    let flags = policy::MonetizationFlags::default();
    let entry = ledger.record_expected(Line::Referrals, types::UsdMicros(expected), &flags)?;
    Ok(Some(entry))
}

/// Confirms a referral entry as real, landed cash. Refuses outright
/// ([`crate::MonetizationError::UnofficialRateCannotBook`]) unless
/// `rate.source` is [`::referrals::RateSource::Official`] — see
/// `tests/expected_vs_booked.rs`.
pub fn book_referral(
    ledger: &dyn Ledger,
    entry: &LedgerEntry,
    rate: &::referrals::Rate,
    booked_usd_micros: types::UsdMicros,
) -> MonetizationResult<LedgerEntry> {
    if rate.source != ::referrals::RateSource::Official {
        return Err(crate::MonetizationError::UnofficialRateCannotBook);
    }
    ledger.book(entry, booked_usd_micros)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("referrals.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn an_official_rate_can_be_recorded_and_then_booked() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let rate = ::referrals::Rate::official(3000); // 30%
        let entry = record_referral_expected(&ledger, &rate, 1_000_000, "owner_terminal")
            .unwrap()
            .unwrap();
        assert_eq!(entry.expected_usd_micros, types::UsdMicros(300_000));
        let booked = book_referral(&ledger, &entry, &rate, types::UsdMicros(300_000)).unwrap();
        assert_eq!(booked.booked_usd_micros, Some(types::UsdMicros(300_000)));
    }

    #[test]
    fn an_unofficial_rate_can_be_recorded_but_never_booked() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let rate = ::referrals::Rate::third_party_unverified(Some(3000));
        let entry = record_referral_expected(&ledger, &rate, 1_000_000, "owner_terminal")
            .unwrap()
            .unwrap();
        let err = book_referral(&ledger, &entry, &rate, types::UsdMicros(300_000)).unwrap_err();
        assert!(matches!(
            err,
            crate::MonetizationError::UnofficialRateCannotBook
        ));
    }

    #[test]
    fn a_rate_with_no_published_figure_records_nothing() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let rate = ::referrals::Rate::third_party_unverified(None);
        let result = record_referral_expected(&ledger, &rate, 1_000_000, "owner_terminal").unwrap();
        assert!(result.is_none());
    }
}
