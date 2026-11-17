//! Every monetization line, including those off. Reads back
//! `storage`'s own `ledger` table (the exact rows `launch`/
//! `monetization` already write) and resolves each into a
//! [`monetization::ExpectedVsBooked`] pair, grouped by line — never
//! re-deriving an amount, only re-presenting what was already booked
//! or expected.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use monetization::{ExpectedVsBooked, Line};

use crate::error::ReportResult;

/// One line's rolled-up totals for the report window: every expected
/// amount summed, every booked amount (when present) summed
/// separately — never collapsed into one "net" figure that would hide
/// an unofficial/unclaimed line's missing booked half.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LineTotals {
    pub line: Line,
    pub expected_usd_micros: types::UsdMicros,
    pub booked_usd_micros: types::UsdMicros,
    pub entry_count: usize,
}

/// Every [`Line`] variant's totals for the window since `since`,
/// **including every line with zero activity** — per FP-29's own
/// "including those off" requirement, a disabled or unused line still
/// appears, at zero, rather than being omitted.
pub fn build_lines_section(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> ReportResult<Vec<LineTotals>> {
    let rows = store.ledger_rows_since(since)?;

    let mut totals: HashMap<Line, LineTotals> = all_lines_at_zero();

    for row in rows {
        let Ok(line) = row.line.parse::<Line>() else {
            // A ledger row this crate does not recognize the line
            // name of (e.g. a future line added after this crate was
            // built) is skipped, not an error — the same "ignore
            // unrelated rows" convention `strategies.rs`/`portfolio`
            // use for a foreign report kind.
            continue;
        };
        let entry = totals.entry(line).or_insert(LineTotals {
            line,
            expected_usd_micros: types::UsdMicros::ZERO,
            booked_usd_micros: types::UsdMicros::ZERO,
            entry_count: 0,
        });
        match row.booked_usd_micros {
            // A pure expectation row (never yet confirmed): count its
            // expected amount once.
            None => {
                entry.expected_usd_micros = (entry.expected_usd_micros + row.expected_usd_micros)
                    .unwrap_or(entry.expected_usd_micros);
            }
            // A booking-confirmation row (per `monetization::DefaultLedger::book`,
            // this echoes the same `expected_usd_micros` its original
            // expectation row already carried) — count only the booked
            // amount here, or the line's "expected" total would double
            // count every confirmed figure.
            Some(booked) => {
                entry.booked_usd_micros =
                    (entry.booked_usd_micros + booked).unwrap_or(entry.booked_usd_micros);
            }
        }
        entry.entry_count += 1;
    }

    Ok(totals.into_values().collect())
}

fn all_lines_at_zero() -> HashMap<Line, LineTotals> {
    const ALL: &[Line] = &[
        Line::TradingPnl,
        Line::CreatorFees,
        Line::CosanteOpinions,
        Line::ShareCallsPublicly,
        Line::PublicTokenLaunchPromo,
        Line::DisclosedSponsorship,
        Line::PaidGroups,
        Line::Referrals,
        Line::CopyTradeSubscriptions,
        Line::AirdropFarming,
        Line::SignalsSale,
    ];
    ALL.iter()
        .map(|&line| {
            (
                line,
                LineTotals {
                    line,
                    expected_usd_micros: types::UsdMicros::ZERO,
                    booked_usd_micros: types::UsdMicros::ZERO,
                    entry_count: 0,
                },
            )
        })
        .collect()
}

/// Converts `totals` into the `ExpectedVsBooked` shape `monetization`
/// itself already defines, for a caller that wants that exact type
/// rather than this crate's own richer [`LineTotals`].
pub fn to_expected_vs_booked(totals: &LineTotals) -> ExpectedVsBooked {
    ExpectedVsBooked {
        line: totals.line,
        expected_usd_micros: totals.expected_usd_micros,
        booked_usd_micros: if totals.entry_count > 0 {
            Some(totals.booked_usd_micros)
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("lines.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn every_line_appears_even_with_zero_activity() {
        let (_dir, db) = open_store();
        let totals = build_lines_section(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert_eq!(totals.len(), 11);
        assert!(totals.iter().all(|t| t.entry_count == 0));
        assert!(
            totals
                .iter()
                .any(|t| t.line == Line::PaidGroups
                    && t.expected_usd_micros == types::UsdMicros::ZERO)
        );
    }

    #[test]
    fn a_real_ledger_row_is_summed_into_its_own_line() {
        let (_dir, db) = open_store();
        use storage::Store;
        let row = storage::LedgerRow::new_expected("creator_fees", types::UsdMicros(500_000));
        db.append_ledger_row(&row).unwrap();

        let totals = build_lines_section(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        let creator_fees = totals.iter().find(|t| t.line == Line::CreatorFees).unwrap();
        assert_eq!(creator_fees.expected_usd_micros, types::UsdMicros(500_000));
        assert_eq!(creator_fees.entry_count, 1);
    }

    #[test]
    fn booking_an_expected_entry_never_double_counts_the_expected_total() {
        // Regression test for a real bug this task's own paper-run
        // demo surfaced: `monetization::DefaultLedger::book` writes a
        // *second* row that echoes the original row's
        // `expected_usd_micros` (so that row stays self-describing on
        // its own) — summing every row's `expected_usd_micros`
        // unconditionally doubled the line's expected total the
        // moment it was booked.
        use monetization::Ledger;
        let (_dir, db) = open_store();
        let ledger = monetization::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        let entry = ledger
            .record_expected(Line::TradingPnl, types::UsdMicros(1_000_000), &flags)
            .unwrap();
        ledger.book(&entry, types::UsdMicros(1_000_000)).unwrap();

        let totals = build_lines_section(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        let trading = totals.iter().find(|t| t.line == Line::TradingPnl).unwrap();
        assert_eq!(trading.expected_usd_micros, types::UsdMicros(1_000_000));
        assert_eq!(trading.booked_usd_micros, types::UsdMicros(1_000_000));
        assert_eq!(trading.entry_count, 2);
    }
}
