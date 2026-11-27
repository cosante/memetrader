//! `storage`: embedded persistence for fills, positions, two-agent votes,
//! the monetization ledger, scored signals, and research report rows.
//! redb by default (a local, single-owner, ACID embedded engine); an
//! optional sqlite backend (`--features sqlite`) exports [`ReportRow`]s
//! for ad-hoc SQL once a future `report` crate needs it.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-07-storage.md` and
//! `plans/ss-2026-11-15/file-tree/07-storage.md` for the full spec this
//! crate implements.
//!
//! This crate never reads or logs a key, never clears the kill switch,
//! and never exposes an MCP tool that raises a cap — it only persists
//! and queries the domain records every other crate hands it.

#![forbid(unsafe_code)]

mod backup;
mod error;
mod fills;
mod idempotency;
mod ledger;
mod migrate;
mod portfolio;
mod positions;
mod prune;
mod redb_backend;
mod schema;
mod signals;
mod votes;

#[cfg(feature = "sqlite")]
mod sqlite_backend;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use redb::Database;

pub use backup::backup_to;
pub use error::{StorageError, StorageResult};
pub use fills::{FillEntryKind, FillRecord};
pub use idempotency::IdempotencyOutcome;
pub use ledger::LedgerRow;
pub use migrate::{applied_schema_version, apply_migrations};
pub use positions::{PositionAccounting, PositionSnapshot};
pub use prune::{prune_expired_votes, prune_signals_before};
pub use schema::{ReportRow, SCHEMA_VERSION};
pub use signals::PersistedSignal;
pub use votes::VoteRecord;

#[cfg(feature = "sqlite")]
pub use sqlite_backend::SqliteReportBackend;

/// Handle to the embedded store, backed by `redb` at `path`.
pub struct Db {
    pub(crate) database: Database,
    pub(crate) path: PathBuf,
}

/// Env var every binary may set to point at a shared store path,
/// mirroring `policy::POLICY_PATH_ENV`'s pattern for the policy file.
pub const DB_PATH_ENV: &str = "MEMETRADER_DB_PATH";
/// Default store path when [`DB_PATH_ENV`] is unset, relative to the
/// process's current working directory.
pub const DEFAULT_DB_PATH: &str = "./data/memetrader.redb";

/// Resolve the store path the same way every binary in this workspace
/// does: [`DB_PATH_ENV`] if set, else [`DEFAULT_DB_PATH`]. The one
/// place that name and default should be spelled out — binaries
/// should call this instead of re-reading `DB_PATH_ENV` themselves.
pub fn resolve_db_path() -> String {
    std::env::var(DB_PATH_ENV).unwrap_or_else(|_| DEFAULT_DB_PATH.to_string())
}

/// Open (creating if absent) the redb-backed store at `path`, applying
/// every pending migration before returning. This is the one entry
/// point every other memetrader crate should use — do not construct a
/// `redb::Database` directly anywhere else in the workspace.
pub fn open(path: impl AsRef<Path>) -> StorageResult<Db> {
    let path = path.as_ref().to_path_buf();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let database = Database::create(&path)?;
    let db = Db { database, path };
    migrate::apply_migrations(&db)?;
    Ok(db)
}

/// Transactional unit of work across multiple collections at once, by
/// logical table name (see [`Store::transaction`]). Object-safe: no
/// generic parameters, so dependents can hold `&mut dyn Tx` without
/// knowing which embedded engine backs it.
pub trait Tx {
    fn put_raw(&mut self, table: &str, key: &str, value: &[u8]) -> StorageResult<()>;
    fn get_raw(&mut self, table: &str, key: &str) -> StorageResult<Option<Vec<u8>>>;
    fn delete_raw(&mut self, table: &str, key: &str) -> StorageResult<()>;
}

/// Everything a dependent crate needs from an open store. Implemented
/// for [`Db`] by `redb_backend`. Kept object-safe (`Box<dyn Store>` /
/// `Arc<dyn Store>` both work) by avoiding generic methods — a future
/// crate (`mcp_server`, `agents_runtime`) can depend on `dyn Store`
/// without ever naming `redb`.
pub trait Store: Send + Sync {
    fn append_fill(&self, fill: &types::Fill) -> StorageResult<()>;
    fn fills_for_intent(&self, intent_id: &str) -> StorageResult<Vec<FillRecord>>;
    fn record_failed_tx_cost(&self, cost: &types::FailedTxCost) -> StorageResult<()>;

    fn put_position_snapshot(
        &self,
        position: &types::Position,
        accounting: PositionAccounting,
    ) -> StorageResult<()>;
    fn position_history(
        &self,
        position_id: types::PositionId,
    ) -> StorageResult<Vec<PositionSnapshot>>;
    /// The most recent snapshot for every distinct position id ever
    /// recorded — see `positions::latest_all`'s own doc comment for why
    /// (`positions::DefaultPositionManager::with_store` rebuilds its
    /// open-position book from this on construction).
    fn latest_position_snapshots(&self) -> StorageResult<Vec<PositionSnapshot>>;

    /// Persists the live portfolio cash balance, overwriting whatever
    /// was recorded before — see `portfolio.rs`'s own doc comment.
    fn set_portfolio_cash(&self, cash_usd_micros: types::UsdMicros) -> StorageResult<()>;
    /// `None` only when this store has never had a cash balance
    /// recorded at all (a brand new store) — never an implicit zero.
    fn portfolio_cash(&self) -> StorageResult<Option<types::UsdMicros>>;

    fn cast_vote(&self, vote: &VoteRecord) -> StorageResult<()>;
    fn active_votes(&self, now: DateTime<Utc>) -> StorageResult<Vec<VoteRecord>>;

    fn append_ledger_row(&self, row: &LedgerRow) -> StorageResult<()>;
    fn ledger_rows_since(&self, since: DateTime<Utc>) -> StorageResult<Vec<LedgerRow>>;

    fn persist_signal(&self, signal: &types::ScoredSignal) -> StorageResult<()>;
    fn persist_signal_with_evidence(
        &self,
        signal: &types::ScoredSignal,
        raw_evidence: types::Untrusted<String>,
    ) -> StorageResult<()>;
    fn recent_signals(&self, limit: usize) -> StorageResult<Vec<types::ScoredSignal>>;

    fn claim_idempotency_key(
        &self,
        key: &types::IdempotencyKey,
    ) -> StorageResult<IdempotencyOutcome>;

    fn put_report(&self, row: &ReportRow) -> StorageResult<()>;
    fn reports_since(&self, since: DateTime<Utc>) -> StorageResult<Vec<ReportRow>>;

    /// Atomic multi-table write. Any error returned by `f` aborts the
    /// whole transaction (nothing `f` wrote is committed).
    fn transaction(&self, f: &mut dyn FnMut(&mut dyn Tx) -> StorageResult<()>)
        -> StorageResult<()>;
}
