//! FP-37-named test: no key material in the report.

use std::sync::Arc;

use chrono::Utc;
use report::{DefaultReporter, Reporter};
use types::UsdMicros;

/// Patterns that would indicate a key/seed/secret leaked into a
/// report — the same shape `logredact::PatternSet` already guards
/// log lines against, checked here on the actual written files.
const FORBIDDEN_SUBSTRINGS: &[&str] = &[
    "private_key",
    "secret_key",
    "PRIVATE KEY",
    "BEGIN RSA",
    "BEGIN OPENSSH",
    "seed phrase",
    "passphrase",
];

#[test]
fn neither_rendered_file_contains_any_key_shaped_text() {
    let store_dir = tempfile::tempdir().unwrap();
    let db = storage::open(store_dir.path().join("no_secrets.redb")).unwrap();

    let portfolio = portfolio::DefaultPortfolio::new(
        Arc::new(positions::DefaultPositionManager::new()),
        UsdMicros::from_usd(100.0).unwrap(),
    );

    let reporter = DefaultReporter::new(&db, &portfolio);
    let report = reporter
        .build(Utc::now() - chrono::Duration::minutes(1))
        .unwrap();

    let out_dir = tempfile::tempdir().unwrap();
    let path = reporter.write(&report, out_dir.path()).unwrap();

    let markdown = std::fs::read_to_string(&path.markdown).unwrap();
    let json_text = std::fs::read_to_string(&path.json).unwrap();

    for needle in FORBIDDEN_SUBSTRINGS {
        assert!(!markdown.contains(needle), "markdown leaked {needle:?}");
        assert!(!json_text.contains(needle), "json leaked {needle:?}");
    }
}

#[test]
fn the_daily_report_type_itself_has_no_secret_shaped_field() {
    // Structural guarantee, not just a text scan: `DailyReport` is
    // built only from `PnlSection`/`StrategiesSection`/`LineTotals` —
    // none of which this crate's own `Cargo.toml` gives any path to a
    // `keystore`/`signer` type, since `report` does not depend on
    // either crate at all.
    let cargo_toml = include_str!("../Cargo.toml");
    assert!(!cargo_toml.contains("keystore"));
    assert!(!cargo_toml.contains("signer"));
}
