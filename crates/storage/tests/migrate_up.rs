//! Migrations apply on an empty store.

#[test]
fn fresh_store_ends_up_at_current_schema_version() {
    let dir = tempfile::tempdir().unwrap();
    // `storage::open` already calls `apply_migrations` internally; call it
    // again explicitly to prove it is idempotent on an already-migrated
    // store (no error, no duplicate work, same resulting version).
    let db = storage::open(dir.path().join("migrate.redb")).unwrap();
    storage::apply_migrations(&db).unwrap();

    let version = storage::applied_schema_version(&db).unwrap();
    assert_eq!(version, storage::SCHEMA_VERSION);
}

#[test]
fn migrations_create_every_collection_table() {
    use storage::Store;

    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("migrate-tables.redb")).unwrap();

    // Each of these would fail with an "unknown table" / "table does not
    // exist" style error if `apply_migrations` had not actually created
    // the table backing it.
    assert!(db.fills_for_intent("nonexistent").unwrap().is_empty());
    assert!(db.active_votes(chrono::Utc::now()).unwrap().is_empty());
    assert!(db
        .ledger_rows_since(chrono::DateTime::<chrono::Utc>::MIN_UTC)
        .unwrap()
        .is_empty());
    assert!(db.recent_signals(10).unwrap().is_empty());
    assert!(db
        .reports_since(chrono::DateTime::<chrono::Utc>::MIN_UTC)
        .unwrap()
        .is_empty());
}
