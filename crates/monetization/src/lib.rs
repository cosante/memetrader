//! `monetization`: all revenue lines in one ledger — trading P&L,
//! creator fees, referrals, optional paid surfaces, farms.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-29-monetization.md` and
//! `plans/ss-2026-11-15/file-tree/29-monetization.md` for the full
//! spec this crate implements, and `plans/ss-2026-11-15/
//! monetization-map.md` for the product-level map [`lines::Line`]
//! types.
//!
//! **One documented deviation from FP-29's own spec:** FP-29 names
//! `launch` (FP-25) as a workspace dependency; `launch`'s own spec
//! names `monetization` right back — a real two-crate cycle (the same
//! shape flagged in `plans/memetrader.md`'s 2026-11-18 entry). This
//! crate does not depend on `launch` at all: [`creator_fees`] accepts
//! a plain [`creator_fees::ClaimedFee`] (pad label + mint string +
//! amount + timestamp) rather than `launch::ClaimIx` — a creator-fee
//! claim that has already landed on-chain does not need `launch`'s
//! own typed instruction-builder shape to be booked, only the
//! confirmed numbers. `launch` itself already writes its own
//! `"creator_fees"` *expected* line directly via
//! `storage::Store::append_ledger_row` (see `launch`'s own doc
//! comment); this crate reads the very same `ledger` table back out
//! via [`DefaultLedger::entries_since`] — no second ledger, no schema
//! change.
//!
//! This crate never reads or logs a key, never raises a `policy::Caps`
//! cap, never clears the kill switch, and never exports the keystore
//! — it does not depend on `keystore`/`signer`/`kill` at all. No
//! function anywhere in this crate's public API can turn a
//! `policy::MonetizationFlags` flag on; every gate here is read-only.

#![forbid(unsafe_code)]

pub mod cosante_isolation;
pub mod creator_fees;
mod error;
pub mod farm;
pub mod lines;
pub mod paid_group;
pub mod referrals;
pub mod signals_sale;
pub mod sponsorship;
pub mod trading;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use error::{MonetizationError, MonetizationResult};
pub use lines::{DisabledLine, Line};

/// One ledger row, the same shape `storage::LedgerRow` persists, with
/// `line` already parsed into a typed [`Line`] instead of a raw
/// string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: String,
    pub line: Line,
    pub expected_usd_micros: types::UsdMicros,
    pub booked_usd_micros: Option<types::UsdMicros>,
    pub recorded_at: DateTime<Utc>,
}

impl LedgerEntry {
    fn from_row(row: storage::LedgerRow) -> MonetizationResult<Self> {
        Ok(Self {
            id: row.id,
            line: row.line.parse()?,
            expected_usd_micros: row.expected_usd_micros,
            booked_usd_micros: row.booked_usd_micros,
            recorded_at: row.recorded_at,
        })
    }
}

/// The expected-vs-booked pair a daily report wants per line — per
/// FP-29's own "Key types" (`ExpectedVsBooked`). `booked_usd_micros`
/// stays `None` for an unofficial referral rate or an unclaimed farm
/// reward, by construction (see `referrals.rs`/`farm.rs`), never a
/// guessed figure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExpectedVsBooked {
    pub line: Line,
    pub expected_usd_micros: types::UsdMicros,
    pub booked_usd_micros: Option<types::UsdMicros>,
}

impl From<&LedgerEntry> for ExpectedVsBooked {
    fn from(entry: &LedgerEntry) -> Self {
        Self {
            line: entry.line,
            expected_usd_micros: entry.expected_usd_micros,
            booked_usd_micros: entry.booked_usd_micros,
        }
    }
}

/// The ledger API used by MCP and the daily report. Object-safe (no
/// generic methods), the same convention `storage::Store` itself uses,
/// so a dependent can hold `&dyn Ledger` without naming a concrete
/// storage backend.
pub trait Ledger {
    /// Records an *expected* figure for `line`. Refuses up front
    /// ([`MonetizationError::LineDisabled`]) if `line` is a
    /// flag-gated line the owner has not turned on — see
    /// `lines::Line::is_enabled`.
    fn record_expected(
        &self,
        line: Line,
        amount: types::UsdMicros,
        flags: &policy::MonetizationFlags,
    ) -> MonetizationResult<LedgerEntry>;

    /// Confirms a previously recorded entry's real, landed amount, and
    /// returns the resulting booked [`LedgerEntry`]. Takes the whole
    /// `entry` (not just its id) because `storage::LedgerRow`s are
    /// append-only — there is no "update row by id" primitive, by
    /// design — so booking appends a fresh row for the same [`Line`]
    /// rather than mutating the original. Does not itself re-check
    /// `Line::is_enabled` (an entry that was allowed to be recorded as
    /// expected stays bookable even if the owner later flips the flag
    /// off — this only ever records history, it never re-authorizes a
    /// new action).
    fn book(
        &self,
        entry: &LedgerEntry,
        booked: types::UsdMicros,
    ) -> MonetizationResult<LedgerEntry>;

    fn entries_since(&self, since: DateTime<Utc>) -> MonetizationResult<Vec<LedgerEntry>>;
}

/// The one real [`Ledger`] implementation, backed by `storage`'s own
/// `ledger` table (the same table `launch` already writes its
/// `"creator_fees"` expected line into directly — see this crate's own
/// top-level doc comment).
pub struct DefaultLedger<'a> {
    store: &'a dyn storage::Store,
}

impl<'a> DefaultLedger<'a> {
    pub fn new(store: &'a dyn storage::Store) -> Self {
        Self { store }
    }
}

impl Ledger for DefaultLedger<'_> {
    fn record_expected(
        &self,
        line: Line,
        amount: types::UsdMicros,
        flags: &policy::MonetizationFlags,
    ) -> MonetizationResult<LedgerEntry> {
        if !line.is_enabled(flags) {
            return Err(MonetizationError::LineDisabled(line));
        }
        let row = storage::LedgerRow::new_expected(line.as_str(), amount);
        self.store.append_ledger_row(&row)?;
        tracing::info!(line = %line, amount = %amount, "monetization: recorded expected line");
        LedgerEntry::from_row(row)
    }

    fn book(
        &self,
        entry: &LedgerEntry,
        booked: types::UsdMicros,
    ) -> MonetizationResult<LedgerEntry> {
        let row = storage::LedgerRow {
            id: format!("{}:booked", entry.id),
            line: entry.line.as_str().to_string(),
            expected_usd_micros: entry.expected_usd_micros,
            booked_usd_micros: Some(booked),
            recorded_at: Utc::now(),
        };
        self.store.append_ledger_row(&row)?;
        LedgerEntry::from_row(row)
    }

    fn entries_since(&self, since: DateTime<Utc>) -> MonetizationResult<Vec<LedgerEntry>> {
        self.store
            .ledger_rows_since(since)?
            .into_iter()
            .map(LedgerEntry::from_row)
            .collect()
    }
}

/// Implemented by each line-specific module (`trading`, `creator_fees`,
/// `referrals`, `sponsorship`, `paid_group`, `signals_sale`, `farm`) so
/// a generic caller (MCP, the daily report) can iterate "every line
/// handler" without matching on [`Line`] itself.
pub trait LineHandler {
    fn line(&self) -> Line;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("monetization.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn record_expected_on_an_always_on_line_succeeds() {
        let (_dir, db) = open_store();
        let ledger = DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        let entry = ledger
            .record_expected(Line::TradingPnl, types::UsdMicros(1_000_000), &flags)
            .unwrap();
        assert_eq!(entry.line, Line::TradingPnl);
        assert_eq!(entry.expected_usd_micros, types::UsdMicros(1_000_000));
        assert!(entry.booked_usd_micros.is_none());
    }

    #[test]
    fn record_expected_on_a_disabled_flag_gated_line_is_refused() {
        let (_dir, db) = open_store();
        let ledger = DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        let err = ledger
            .record_expected(Line::PaidGroups, types::UsdMicros(1_000_000), &flags)
            .unwrap_err();
        assert!(matches!(
            err,
            MonetizationError::LineDisabled(Line::PaidGroups)
        ));
    }

    #[test]
    fn entries_since_reads_back_what_launch_itself_already_wrote() {
        let (_dir, db) = open_store();
        // Mirrors exactly what `launch::record_expected_creator_fee`
        // does — a direct `storage::Store::append_ledger_row` call,
        // with no `monetization` crate involved on that side.
        use storage::Store;
        let row = storage::LedgerRow::new_expected("creator_fees", types::UsdMicros(0));
        db.append_ledger_row(&row).unwrap();

        let ledger = DefaultLedger::new(&db);
        let entries = ledger
            .entries_since(Utc::now() - chrono::Duration::minutes(1))
            .unwrap();
        assert!(entries.iter().any(|e| e.line == Line::CreatorFees));
    }
}
