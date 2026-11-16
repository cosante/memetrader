//! Optional sqlite backend (`--features sqlite`) for ad-hoc SQL
//! reporting.
//!
//! This is deliberately **not** a second implementation of `Store`/`Tx`:
//! redb stays the single source of truth for every collection. This
//! module only ever *exports* [`ReportRow`]s into a real SQL table so a
//! future `report` crate (or the owner, by hand) can run ad-hoc
//! `SELECT`s that redb's typed key-value tables don't support. Off by
//! default; not exercised by `cargo test -p storage` without
//! `--features sqlite`.

use sqlx::sqlite::{SqlitePool, SqlitePoolOptions};
use sqlx::Row;

use crate::error::{StorageError, StorageResult};
use crate::schema::ReportRow;

/// A small, local sqlite file holding one `reports` table, kept in sync
/// by explicit [`SqliteReportBackend::export`] calls from the owner of a
/// redb [`crate::Db`] — never opened implicitly, never the source of
/// truth.
pub struct SqliteReportBackend {
    pool: SqlitePool,
}

impl SqliteReportBackend {
    /// Open (creating if absent) the sqlite file at `path` and ensure
    /// the `reports` table exists.
    pub async fn open(path: impl AsRef<std::path::Path>) -> StorageResult<Self> {
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let url = format!("sqlite://{}?mode=rwc", path.as_ref().display());
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS reports (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                generated_at TEXT NOT NULL,
                summary TEXT NOT NULL,
                value_usd_micros INTEGER NOT NULL
            )",
        )
        .execute(&pool)
        .await?;
        Ok(Self { pool })
    }

    /// Insert or update one report row by id.
    pub async fn export(&self, row: &ReportRow) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO reports (id, kind, generated_at, summary, value_usd_micros)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                kind = excluded.kind,
                generated_at = excluded.generated_at,
                summary = excluded.summary,
                value_usd_micros = excluded.value_usd_micros",
        )
        .bind(&row.id)
        .bind(&row.kind)
        .bind(row.generated_at.to_rfc3339())
        .bind(&row.summary)
        .bind(row.value_usd_micros)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Run an owner-authored, read-only `SELECT` against the `reports`
    /// table and map every row back into a [`ReportRow`]. Callers are
    /// responsible for the SQL text; this never accepts untrusted input
    /// (no agent-facing MCP tool should ever call this with LLM-produced
    /// SQL).
    pub async fn query_raw(&self, sql: &str) -> StorageResult<Vec<ReportRow>> {
        let rows = sqlx::query(sql).fetch_all(&self.pool).await?;
        rows.into_iter()
            .map(|r| {
                let generated_at_raw: String = r.try_get("generated_at")?;
                let generated_at = chrono::DateTime::parse_from_rfc3339(&generated_at_raw)
                    .map(|dt| dt.with_timezone(&chrono::Utc))
                    .map_err(|e| StorageError::DateTimeParse(e.to_string()))?;
                Ok(ReportRow {
                    id: r.try_get("id")?,
                    kind: r.try_get("kind")?,
                    generated_at,
                    summary: r.try_get("summary")?,
                    value_usd_micros: r.try_get("value_usd_micros")?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[tokio::test]
    async fn export_and_query_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let backend = SqliteReportBackend::open(dir.path().join("reports.sqlite3"))
            .await
            .unwrap();

        let row = ReportRow {
            id: "report-1".to_string(),
            kind: "daily_pnl".to_string(),
            generated_at: Utc::now(),
            summary: "paper P&L for the day".to_string(),
            value_usd_micros: 12_345_000,
        };
        backend.export(&row).await.unwrap();

        let got = backend
            .query_raw("SELECT * FROM reports WHERE kind = 'daily_pnl'")
            .await
            .unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "report-1");
        assert_eq!(got[0].value_usd_micros, 12_345_000);
    }
}
