//! Online backup of the embedded db to an owner path.
//!
//! redb is copy-on-write and MVCC: as long as a read transaction stays
//! open, every page visible to it stays intact on disk even if a
//! concurrent writer commits new pages afterward. Opening (and holding)
//! a read transaction for the duration of a raw file copy therefore
//! gives a point-in-time-consistent backup without redb needing to
//! expose a dedicated backup API, and without blocking a concurrent
//! writer (the writer just creates new pages; it never overwrites ones
//! the open read transaction can still see).

use std::path::Path;

use redb::ReadableDatabase;

use crate::error::StorageResult;
use crate::Db;

/// Copy a consistent snapshot of `db` to `dest_path`. Safe to call while
/// the process (or another process, for a single-owner deploy) keeps
/// using `db` normally.
pub fn backup_to(db: &Db, dest_path: impl AsRef<Path>) -> StorageResult<()> {
    // Pin the current MVCC snapshot for the duration of the copy below.
    let _snapshot_guard = db.database.begin_read()?;
    let dest_path = dest_path.as_ref();
    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::copy(&db.path, dest_path)?;
    tracing::info!(dest = %dest_path.display(), "storage: backup written");
    Ok(())
}
