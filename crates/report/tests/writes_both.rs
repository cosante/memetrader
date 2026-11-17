//! FP-37-named test: both files are written and agree.

use std::sync::Arc;

use chrono::Utc;
use report::{DefaultReporter, Reporter};
use types::UsdMicros;

#[test]
fn both_files_are_written_and_agree_on_the_same_numbers() {
    let store_dir = tempfile::tempdir().unwrap();
    let db = storage::open(store_dir.path().join("writes_both.redb")).unwrap();

    let portfolio = portfolio::DefaultPortfolio::new(
        Arc::new(positions::DefaultPositionManager::new()),
        UsdMicros::from_usd(2_500.0).unwrap(),
    );

    let reporter = DefaultReporter::new(&db, &portfolio);
    let report = reporter
        .build(Utc::now() - chrono::Duration::minutes(1))
        .unwrap();

    let out_dir = tempfile::tempdir().unwrap();
    let path = reporter.write(&report, out_dir.path()).unwrap();

    let markdown = std::fs::read_to_string(&path.markdown).unwrap();
    let json_text = std::fs::read_to_string(&path.json).unwrap();
    let decoded: report::DailyReport = serde_json::from_str(&json_text).unwrap();

    // Same underlying number, in both renderings.
    assert!(markdown.contains(&decoded.pnl.cash_usd_micros.to_string()));
    assert_eq!(
        decoded.pnl.cash_usd_micros,
        UsdMicros::from_usd(2_500.0).unwrap()
    );
}
