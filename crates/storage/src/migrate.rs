//! Apply numbered migrations. Each migration is `(version, name, fn)`;
//! `apply_migrations` runs every migration whose version is not yet
//! recorded in the `__migrations` table, records it, and commits once.
//! Migrations never run twice (re-running `apply_migrations` on an
//! already-migrated store is a no-op), and today's only migration just
//! ensures every collection table exists — a future schema change (e.g.
//! renaming a field) adds a new numbered step here rather than mutating
//! this one.

use std::collections::BTreeSet;

use redb::{ReadableDatabase, ReadableTable, WriteTransaction};

use crate::error::StorageResult;
use crate::schema::{
    FILLS, IDEMPOTENCY, LEDGER, MIGRATIONS, PORTFOLIO, POSITIONS, REPORTS, SIGNALS, VOTES,
};
use crate::Db;

type MigrationFn = fn(&WriteTransaction) -> StorageResult<()>;

struct Migration {
    version: u64,
    name: &'static str,
    run: MigrationFn,
}

fn migrations() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            name: "create_core_tables",
            run: create_core_tables,
        },
        Migration {
            version: 2,
            name: "create_portfolio_table",
            run: create_portfolio_table,
        },
    ]
}

fn create_core_tables(write_txn: &WriteTransaction) -> StorageResult<()> {
    write_txn.open_table(FILLS)?;
    write_txn.open_table(POSITIONS)?;
    write_txn.open_table(VOTES)?;
    write_txn.open_table(LEDGER)?;
    write_txn.open_table(SIGNALS)?;
    write_txn.open_table(REPORTS)?;
    write_txn.open_table(IDEMPOTENCY)?;
    Ok(())
}

/// Added 2026-11-25, alongside `portfolio`'s own persisted cash — a
/// separate numbered step (not folded into `create_core_tables`) so an
/// already-migrated store only ever runs the one new step it is
/// actually missing, per this module's own top-level doc comment.
fn create_portfolio_table(write_txn: &WriteTransaction) -> StorageResult<()> {
    write_txn.open_table(PORTFOLIO)?;
    Ok(())
}

fn applied_versions(db: &Db) -> StorageResult<BTreeSet<u64>> {
    let read_txn = db.database.begin_read()?;
    let mut set = BTreeSet::new();
    match read_txn.open_table(MIGRATIONS) {
        Ok(table) => {
            for item in table.iter()? {
                let (key, _) = item?;
                set.insert(key.value());
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    Ok(set)
}

/// Run every migration not yet recorded for `db`, in version order,
/// inside one write transaction (so a crash or panic partway through
/// leaves the store at its previous, fully-migrated state rather than a
/// half-applied one).
pub fn apply_migrations(db: &Db) -> StorageResult<()> {
    let applied = applied_versions(db)?;
    let mut pending = migrations();
    pending.sort_by_key(|m| m.version);
    let write_txn = db.database.begin_write()?;
    for migration in &pending {
        if applied.contains(&migration.version) {
            continue;
        }
        (migration.run)(&write_txn)?;
        {
            let mut table = write_txn.open_table(MIGRATIONS)?;
            table.insert(migration.version, migration.name)?;
        }
        tracing::info!(
            version = migration.version,
            name = migration.name,
            "storage: migration applied"
        );
    }
    write_txn.commit()?;
    Ok(())
}

/// Highest migration version recorded as applied, or `0` on a brand new
/// store before `apply_migrations` has ever run.
pub fn applied_schema_version(db: &Db) -> StorageResult<u64> {
    Ok(applied_versions(db)?.into_iter().max().unwrap_or(0))
}
