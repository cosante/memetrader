//! Append-only decision journal: every scan, gate verdict, paper
//! fill, and exit this engine makes gets one real row, written to a
//! real SQLite file under `data/shadow/` (default
//! `data/shadow/shadow.sqlite3`, overridable via
//! [`ShadowConfig::data_dir`](crate::ShadowConfig)). `rusqlite` is
//! already a real dependency of this workspace (`evalkit` uses it for
//! its own backtest report), so this reuses that choice rather than
//! adding a second embedded-DB crate.
//!
//! One connection, opened once, kept open for the process lifetime —
//! `rusqlite::Connection` is not `Sync`, so [`Journal`] is used from the
//! single-threaded tokio runtime [`crate::engine`] builds, never shared
//! across OS threads.

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;
use std::path::Path;

use crate::error::{ShadowError, ShadowResult};

/// One journaled decision. `kind` is a short, stable tag (`"scan"`,
/// `"skip_risk"`, `"skip_onchain"`, `"open_paper"`, `"exit_paper"`,
/// `"heartbeat"`, `"error"`) — kept as a plain `&'static str` rather
/// than an enum so a future event kind never needs a schema migration,
/// only a new tag.
#[derive(Debug, Clone, Serialize)]
pub struct JournalEntry {
    pub ts: DateTime<Utc>,
    pub kind: &'static str,
    pub mint: Option<String>,
    /// Arbitrary structured detail for this entry — the risk report, the
    /// fill price, the exit reason, whatever `kind` needs. Stored as a
    /// JSON string column so the schema never has to grow a column per
    /// event kind.
    pub detail: serde_json::Value,
}

impl JournalEntry {
    pub fn new(kind: &'static str, mint: Option<String>, detail: serde_json::Value) -> Self {
        Self {
            ts: Utc::now(),
            kind,
            mint,
            detail,
        }
    }
}

/// The append-only journal itself.
pub struct Journal {
    conn: Connection,
}

impl Journal {
    /// Opens (creating if needed) the journal database at `path`,
    /// creating its parent directory and the one `decisions` table if
    /// either is missing. WAL mode so a concurrent read (e.g. `sqlite3
    /// data/shadow/shadow.sqlite3 'select ...'` while the engine is
    /// still running) never blocks on the writer.
    pub fn open(path: impl AsRef<Path>) -> ShadowResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ShadowError::Journal(format!("create_dir_all {parent:?}: {e}")))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| ShadowError::Journal(format!("open {path:?}: {e}")))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS decisions (
                 id       INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts       TEXT NOT NULL,
                 kind     TEXT NOT NULL,
                 mint     TEXT,
                 detail   TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS decisions_kind_idx ON decisions(kind);
             CREATE INDEX IF NOT EXISTS decisions_mint_idx ON decisions(mint);",
        )
        .map_err(|e| ShadowError::Journal(format!("create schema: {e}")))?;
        Ok(Self { conn })
    }

    /// In-memory journal — for tests that want a real `Journal` without
    /// touching the filesystem at all.
    #[cfg(test)]
    pub fn open_in_memory() -> ShadowResult<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ShadowError::Journal(format!("open in-memory: {e}")))?;
        conn.execute_batch(
            "CREATE TABLE decisions (
                 id       INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts       TEXT NOT NULL,
                 kind     TEXT NOT NULL,
                 mint     TEXT,
                 detail   TEXT NOT NULL
             );",
        )
        .map_err(|e| ShadowError::Journal(format!("create schema: {e}")))?;
        Ok(Self { conn })
    }

    pub fn append(&self, entry: &JournalEntry) -> ShadowResult<()> {
        self.conn
            .execute(
                "INSERT INTO decisions (ts, kind, mint, detail) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    entry.ts.to_rfc3339(),
                    entry.kind,
                    entry.mint,
                    entry.detail.to_string(),
                ],
            )
            .map_err(|e| ShadowError::Journal(format!("insert: {e}")))?;
        Ok(())
    }

    /// Total row count — used by the launchd-proof check and by tests.
    pub fn count(&self) -> ShadowResult<u64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM decisions", [], |row| row.get(0))
            .map_err(|e| ShadowError::Journal(format!("count: {e}")))
    }

    /// Row counts grouped by `kind` — what the 10-minute live proof
    /// reports (see `ops/README.md`).
    pub fn counts_by_kind(&self) -> ShadowResult<Vec<(String, u64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT kind, COUNT(*) FROM decisions GROUP BY kind ORDER BY kind")
            .map_err(|e| ShadowError::Journal(format!("prepare: {e}")))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
            })
            .map_err(|e| ShadowError::Journal(format!("query_map: {e}")))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| ShadowError::Journal(format!("collect: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_and_counts_real_rows() {
        let journal = Journal::open_in_memory().unwrap();
        assert_eq!(journal.count().unwrap(), 0);

        journal
            .append(&JournalEntry::new(
                "scan",
                None,
                serde_json::json!({"candidates": 3}),
            ))
            .unwrap();
        journal
            .append(&JournalEntry::new(
                "open_paper",
                Some("Mint111".to_string()),
                serde_json::json!({"price_usd": 0.001}),
            ))
            .unwrap();

        assert_eq!(journal.count().unwrap(), 2);
        let by_kind = journal.counts_by_kind().unwrap();
        assert_eq!(
            by_kind,
            vec![("open_paper".to_string(), 1), ("scan".to_string(), 1),]
        );
    }

    #[test]
    fn open_creates_the_parent_directory_and_file_for_real() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("shadow.sqlite3");
        let journal = Journal::open(&path).unwrap();
        journal
            .append(&JournalEntry::new("heartbeat", None, serde_json::json!({})))
            .unwrap();
        drop(journal);
        assert!(path.exists());

        // Re-open the same file and see the row that was really
        // persisted to disk, not just held in the first connection's
        // memory.
        let reopened = Journal::open(&path).unwrap();
        assert_eq!(reopened.count().unwrap(), 1);
    }
}
