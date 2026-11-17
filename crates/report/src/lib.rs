//! `report`: daily P&L and monetization report for the owner, plus
//! agent-readable JSON. Writes `data/reports/YYYY-MM-DD-pnl.md` and
//! `data/reports/YYYY-MM-DD-pnl.json` from the exact same in-memory
//! [`DailyReport`] — the owner-facing markdown and the agent-facing
//! JSON can never disagree because nothing here computes a number
//! twice.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-37-report.md` and
//! `plans/ss-2026-11-15/file-tree/37-report.md` for the full spec this
//! crate implements.
//!
//! This crate never reads or logs a key, never raises a
//! `policy::Caps` cap, never clears the kill switch, and never
//! exports the keystore — it does not depend on
//! `keystore`/`signer`/`kill` at all. Every number in a report is read
//! back from storage/portfolio/strategy/promote, never re-derived or
//! guessed; see `tests/no_secrets.rs`.

#![forbid(unsafe_code)]

pub mod error;
pub mod json;
pub mod lines;
pub mod markdown;
pub mod pnl;
pub mod strategies;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use error::{ReportError, ReportResult};
pub use lines::LineTotals;
pub use pnl::PnlSection;
pub use strategies::{PromotionChange, StrategiesSection};

/// The full daily report, built once and rendered two ways
/// (`markdown::render_markdown`, `json::render_json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyReport {
    pub generated_at: DateTime<Utc>,
    pub pnl: PnlSection,
    pub strategies: StrategiesSection,
    pub lines: Vec<LineTotals>,
}

/// Where a report's two files were (or would be) written, per FP-37's
/// own "Key types": `ReportPath`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportPath {
    pub markdown: PathBuf,
    pub json: PathBuf,
}

impl ReportPath {
    /// `data/reports/YYYY-MM-DD-pnl.{md,json}` under `root`, dated in
    /// Europe/Istanbul (the same convention `markdown::render_markdown`
    /// uses for the report's own header), not UTC — a report generated
    /// at 23:30 UTC and one at 01:30 UTC the same Istanbul morning
    /// should not land in two different days' files.
    pub fn for_day(root: impl AsRef<Path>, generated_at: DateTime<Utc>) -> Self {
        let istanbul_date = types::to_istanbul(generated_at).format("%Y-%m-%d");
        let root = root.as_ref();
        Self {
            markdown: root.join(format!("{istanbul_date}-pnl.md")),
            json: root.join(format!("{istanbul_date}-pnl.json")),
        }
    }
}

/// Implemented by [`DefaultReporter`]. `build` assembles a
/// [`DailyReport`]; `write` renders and persists both files.
pub trait Reporter {
    fn build(&self, since: DateTime<Utc>) -> ReportResult<DailyReport>;
    fn write(&self, report: &DailyReport, root: impl AsRef<Path>) -> ReportResult<ReportPath>;
}

/// The one real [`Reporter`] implementation.
pub struct DefaultReporter<'a> {
    store: &'a dyn storage::Store,
    portfolio: &'a dyn portfolio::PortfolioView,
}

impl<'a> DefaultReporter<'a> {
    pub fn new(store: &'a dyn storage::Store, portfolio: &'a dyn portfolio::PortfolioView) -> Self {
        Self { store, portfolio }
    }
}

impl Reporter for DefaultReporter<'_> {
    fn build(&self, since: DateTime<Utc>) -> ReportResult<DailyReport> {
        let pnl = pnl::build_pnl_section(self.portfolio)?;
        let strategies = strategies::build_strategies_section(self.store, since)?;
        let lines = lines::build_lines_section(self.store, since)?;
        Ok(DailyReport {
            generated_at: Utc::now(),
            pnl,
            strategies,
            lines,
        })
    }

    fn write(&self, report: &DailyReport, root: impl AsRef<Path>) -> ReportResult<ReportPath> {
        let root = root.as_ref();
        std::fs::create_dir_all(root).map_err(|e| ReportError::Io {
            path: root.display().to_string(),
            source: e,
        })?;

        let path = ReportPath::for_day(root, report.generated_at);

        let markdown = markdown::render_markdown(report);
        std::fs::write(&path.markdown, &markdown).map_err(|e| ReportError::Io {
            path: path.markdown.display().to_string(),
            source: e,
        })?;

        let json = json::render_json(report)?;
        std::fs::write(&path.json, &json).map_err(|e| ReportError::Io {
            path: path.json.display().to_string(),
            source: e,
        })?;

        tracing::info!(
            markdown = %path.markdown.display(),
            json = %path.json.display(),
            "report: wrote daily report"
        );
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use types::UsdMicros;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("report.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn build_then_write_produces_both_files() {
        let (_dir, db) = open_store();
        let portfolio = portfolio::DefaultPortfolio::new(
            Arc::new(positions::DefaultPositionManager::new()),
            UsdMicros::from_usd(500.0).unwrap(),
        );
        let reporter = DefaultReporter::new(&db, &portfolio);

        let report = reporter
            .build(Utc::now() - chrono::Duration::minutes(1))
            .unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let path = reporter.write(&report, out_dir.path()).unwrap();

        assert!(path.markdown.exists());
        assert!(path.json.exists());
    }

    #[test]
    fn report_path_dates_by_istanbul_time_not_utc() {
        // 23:30 UTC on 2026-01-01 is already 2026-01-02 in Istanbul
        // (UTC+3), so the two must not land on the same filename.
        use chrono::TimeZone;
        let utc_late = Utc.with_ymd_and_hms(2026, 1, 1, 23, 30, 0).unwrap();
        let path = ReportPath::for_day("/tmp/does-not-matter", utc_late);
        assert!(path.markdown.to_string_lossy().contains("2026-01-02"));
    }
}
