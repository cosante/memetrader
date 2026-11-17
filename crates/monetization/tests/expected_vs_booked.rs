//! FP-29-named test: unofficial referral rates cannot be booked as
//! cash.

use monetization::referrals::{book_referral, record_referral_expected};
use monetization::{DefaultLedger, MonetizationError};
use tempfile::tempdir;

#[test]
fn an_unofficial_rate_records_an_expected_figure_but_never_books() {
    let dir = tempdir().unwrap();
    let db = storage::open(dir.path().join("expected_vs_booked.redb")).unwrap();
    let ledger = DefaultLedger::new(&db);

    // A real third-party-compiled rate, e.g. one of the ones recorded
    // in `research/08-referrals-and-affiliates.md` — never confirmed
    // on the venue's own docs.
    let unofficial = referrals::Rate::third_party_unverified(Some(3000));
    let entry = record_referral_expected(&ledger, &unofficial, 10_000_000, "owner_terminal")
        .unwrap()
        .expect("an unofficial but published rate still yields a visible expected figure");
    assert_eq!(entry.expected_usd_micros, types::UsdMicros(3_000_000));
    assert!(entry.booked_usd_micros.is_none());

    let err = book_referral(&ledger, &entry, &unofficial, types::UsdMicros(3_000_000))
        .expect_err("an unofficial rate must never be booked as confirmed cash");
    assert!(matches!(err, MonetizationError::UnofficialRateCannotBook));

    // Re-confirm the same figure officially: now it can book.
    let official = referrals::Rate::official(3000);
    let booked = book_referral(&ledger, &entry, &official, types::UsdMicros(3_000_000))
        .expect("an official rate books cleanly");
    assert_eq!(booked.booked_usd_micros, Some(types::UsdMicros(3_000_000)));
}
