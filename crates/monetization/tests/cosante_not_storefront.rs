//! FP-29-named test: a Cosante post does not create a referral row.

use chrono::Utc;
use monetization::referrals::record_referral_expected;
use monetization::{DefaultLedger, Ledger, MonetizationError};
use tempfile::tempdir;

#[test]
fn a_cosante_sourced_referral_attempt_creates_no_ledger_row() {
    let dir = tempdir().unwrap();
    let db = storage::open(dir.path().join("cosante_not_storefront.redb")).unwrap();
    let ledger = DefaultLedger::new(&db);

    let rate = referrals::Rate::official(3000);
    let err = record_referral_expected(&ledger, &rate, 10_000_000, "@cosanteshills draft-7")
        .expect_err("Cosante must never be credited as a referral source");
    assert!(matches!(err, MonetizationError::CosanteNotAStorefront(_)));

    // No row was written at all — not even an unattributed one.
    let entries = ledger
        .entries_since(Utc::now() - chrono::Duration::minutes(1))
        .unwrap();
    assert!(entries.is_empty());
}
