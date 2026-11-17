//! FP-29-named test: MCP (or any other caller) cannot flip a `Disabled`
//! line on. There is no function anywhere in this crate's public API
//! that sets a `policy::MonetizationFlags` field — the only way a line
//! goes from off to on is the owner hand-editing `POLICY.toml`.

use monetization::{DefaultLedger, Ledger, Line, MonetizationError};
use tempfile::tempdir;

#[test]
fn every_off_by_default_line_is_refused_until_the_owner_edits_policy_toml() {
    let dir = tempdir().unwrap();
    let db = storage::open(dir.path().join("disabled.redb")).unwrap();
    let ledger = DefaultLedger::new(&db);

    // The owner has not edited POLICY.toml — every public-facing flag
    // is still at its safe `Default::default()` value.
    let flags = policy::MonetizationFlags::default();

    for line in [
        Line::ShareCallsPublicly,
        Line::PublicTokenLaunchPromo,
        Line::DisclosedSponsorship,
        Line::PaidGroups,
        Line::CopyTradeSubscriptions,
        Line::SignalsSale,
    ] {
        let err = ledger
            .record_expected(line, types::UsdMicros(1), &flags)
            .unwrap_err();
        assert!(matches!(err, MonetizationError::LineDisabled(l) if l == line));
    }
}
