//! Backup restores to an equivalent store.

use storage::Store;

#[test]
fn backup_then_open_sees_the_same_data() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.redb");
    let backup_path = dir.path().join("backups").join("source-backup.redb");

    let db = storage::open(&source_path).unwrap();
    let row = storage::LedgerRow::new_expected("creator_fees", types::UsdMicros(777_000));
    db.append_ledger_row(&row).unwrap();

    storage::backup_to(&db, &backup_path).unwrap();
    assert!(backup_path.exists());

    // Open the backup as a brand new store (not the original handle) and
    // confirm it has the ledger row the original had at backup time.
    let restored = storage::open(&backup_path).unwrap();
    let since = row.recorded_at - chrono::Duration::seconds(1);
    let rows = restored.ledger_rows_since(since).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, row.id);
    assert_eq!(rows[0].expected_usd_micros, types::UsdMicros(777_000));
}

#[test]
fn backup_after_more_writes_still_reflects_latest_state() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source2.redb");
    let backup_path = dir.path().join("source2-backup.redb");

    let db = storage::open(&source_path).unwrap();
    let row_a = storage::LedgerRow::new_expected("referrals", types::UsdMicros(1));
    db.append_ledger_row(&row_a).unwrap();

    let row_b = storage::LedgerRow::new_expected("referrals", types::UsdMicros(2));
    db.append_ledger_row(&row_b).unwrap();

    storage::backup_to(&db, &backup_path).unwrap();

    let restored = storage::open(&backup_path).unwrap();
    let since = row_a.recorded_at - chrono::Duration::seconds(1);
    let rows = restored.ledger_rows_since(since).unwrap();
    assert_eq!(rows.len(), 2);
}
