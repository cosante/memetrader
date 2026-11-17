//! Point-in-time snapshot persisted for reports. Bundles
//! [`crate::equity::Equity`], [`crate::exposure::Exposure`], and
//! (when there is enough history) [`crate::drawdown::Drawdown`] into
//! one JSON-serializable record, and persists it through
//! `storage::Store::put_report` — the same `ReportRow` collection
//! that crate's own `schema.rs` doc comment already calls out as
//! meant for "a future `report`/`promote` crate"; a portfolio
//! snapshot is exactly that, one row at a time, `kind ==
//! "portfolio_snapshot"`. `storage::Tx::put_raw`'s table dispatch is
//! deliberately restricted to `storage`'s own seven known collections
//! (see that crate's `ensure_known_table`), so this crate does not
//! invent its own table name — it writes into the one collection
//! already shaped for exactly this.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::drawdown::Drawdown;
use crate::equity::Equity;
use crate::error::{PortfolioError, PortfolioResult};
use crate::exposure::Exposure;

/// `ReportRow.kind` this crate always writes and only ever reads back
/// under — a stray `reports_since` row from a different future writer
/// (e.g. a real `report` crate) is never misparsed as a portfolio
/// snapshot.
pub const REPORT_KIND: &str = "portfolio_snapshot";

/// Everything one portfolio snapshot captures. `drawdown` is `None`
/// when the caller has not supplied enough equity history yet (a
/// single point can have no peak-to-trough to report) — never a fake
/// zero-drawdown placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub equity: Equity,
    pub exposure: Exposure,
    pub drawdown: Option<Drawdown>,
    /// The chain slot this snapshot was stamped at, via
    /// [`stamp_current_slot`], when the caller chose to fetch one.
    /// `None` for a snapshot built offline/in tests.
    pub slot: Option<u64>,
    pub generated_at: DateTime<Utc>,
}

impl Snapshot {
    pub fn new(
        equity: Equity,
        exposure: Exposure,
        drawdown: Option<Drawdown>,
        generated_at: DateTime<Utc>,
    ) -> Self {
        Self {
            equity,
            exposure,
            drawdown,
            slot: None,
            generated_at,
        }
    }

    pub fn with_slot(mut self, slot: u64) -> Self {
        self.slot = Some(slot);
        self
    }

    fn report_id(&self) -> String {
        format!(
            "{}#{:020}#{}",
            REPORT_KIND,
            self.generated_at.timestamp_millis().max(0),
            uuid::Uuid::new_v4()
        )
    }

    fn to_report_row(&self) -> PortfolioResult<storage::ReportRow> {
        let summary = serde_json::to_string(self)?;
        let value_usd_micros = self.equity.total_usd_micros()?.0;
        Ok(storage::ReportRow {
            id: self.report_id(),
            kind: REPORT_KIND.to_string(),
            generated_at: self.generated_at,
            summary,
            value_usd_micros,
        })
    }
}

/// Persists `snapshot` through `store`, as one `ReportRow`.
pub fn persist_snapshot(store: &dyn storage::Store, snapshot: &Snapshot) -> PortfolioResult<()> {
    let row = snapshot.to_report_row()?;
    store.put_report(&row)?;
    Ok(())
}

/// Loads every portfolio snapshot recorded since `since`, decoding
/// only the rows this crate itself wrote (`kind == REPORT_KIND`) and
/// skipping any other writer's report rows rather than erroring on
/// them — this collection is shared workspace-wide.
pub fn snapshots_since(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> PortfolioResult<Vec<Snapshot>> {
    let rows = store.reports_since(since)?;
    let mut out = Vec::new();
    for row in rows {
        if row.kind != REPORT_KIND {
            continue;
        }
        let snapshot: Snapshot =
            serde_json::from_str(&row.summary).map_err(|e| PortfolioError::BadSnapshot {
                id: row.id.clone(),
                reason: e.to_string(),
            })?;
        out.push(snapshot);
    }
    out.sort_by_key(|s| s.generated_at);
    Ok(out)
}

/// Fetches the current chain slot via `confirmer` and stamps it onto
/// `snapshot`. The one place in this crate that performs real network
/// I/O; every other function here is pure or local-storage-only.
pub async fn stamp_current_slot(
    confirmer: &dyn rpc::Confirmer,
    snapshot: Snapshot,
) -> PortfolioResult<Snapshot> {
    let slot = confirmer.current_slot().await?;
    Ok(snapshot.with_slot(slot))
}

#[cfg(test)]
mod tests {
    use storage::Store;
    use types::UsdMicros;

    use super::*;
    use crate::exposure::Exposure as PortfolioExposure;

    fn fixture_equity() -> Equity {
        Equity::from_positions(UsdMicros::from_usd(1_000.0).unwrap(), &[], Utc::now()).unwrap()
    }

    fn fixture_exposure() -> PortfolioExposure {
        PortfolioExposure {
            by_venue: vec![],
            by_mint: vec![],
            total_gross_usd_micros: UsdMicros::ZERO,
            total_net_usd_micros: UsdMicros::ZERO,
        }
    }

    #[test]
    fn persisting_then_reading_back_round_trips_the_same_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("portfolio.redb")).unwrap();

        let generated_at = Utc::now();
        let snapshot = Snapshot::new(fixture_equity(), fixture_exposure(), None, generated_at);
        persist_snapshot(&db, &snapshot).unwrap();

        let loaded = snapshots_since(&db, generated_at - chrono::Duration::seconds(1)).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[0].equity.total_usd_micros().unwrap(),
            UsdMicros::from_usd(1_000.0).unwrap()
        );
    }

    #[test]
    fn a_report_row_of_a_different_kind_is_never_misread_as_a_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("portfolio2.redb")).unwrap();

        let foreign_row = storage::ReportRow {
            id: "other-writer-row".to_string(),
            kind: "something_else".to_string(),
            generated_at: Utc::now(),
            summary: "not json this crate understands".to_string(),
            value_usd_micros: 0,
        };
        db.put_report(&foreign_row).unwrap();

        let loaded = snapshots_since(&db, Utc::now() - chrono::Duration::seconds(5)).unwrap();
        assert!(loaded.is_empty());
    }

    struct FixedSlotConfirmer(u64);

    #[async_trait::async_trait]
    impl rpc::Confirmer for FixedSlotConfirmer {
        async fn confirm_signature(
            &self,
            _signature: &str,
        ) -> rpc::RpcResult<rpc::ConfirmationStatus> {
            panic!("not exercised by this test")
        }

        async fn current_slot(&self) -> rpc::RpcResult<u64> {
            Ok(self.0)
        }
    }

    #[tokio::test]
    async fn stamp_current_slot_fetches_a_real_slot_through_the_confirmer_trait() {
        let snapshot = Snapshot::new(fixture_equity(), fixture_exposure(), None, Utc::now());
        let stamped = stamp_current_slot(&FixedSlotConfirmer(42), snapshot)
            .await
            .unwrap();
        assert_eq!(stamped.slot, Some(42));
    }
}
