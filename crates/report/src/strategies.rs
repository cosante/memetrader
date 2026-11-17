//! Per-strategy attribution and promotion changes. Reads the exact
//! `storage::ReportRow`s `strategy::attribution::record_pnl` and
//! `promote::audit::{record_promotion, record_rollback}` already
//! write (`kind == "strategy_attribution"` / `"promotion"` /
//! `"rollback"`), never re-deriving a number this crate did not
//! itself compute.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{ReportError, ReportResult};

pub const STRATEGY_ATTRIBUTION_KIND: &str = "strategy_attribution";
pub const PROMOTION_KIND: &str = "promotion";
pub const ROLLBACK_KIND: &str = "rollback";

/// One promotion or rollback decision, kept distinct (not merged into
/// one enum) so a reader can trivially tell "how many of each
/// happened today" without matching.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PromotionChange {
    Promoted(promote::Promotion),
    RolledBack(promote::Rollback),
}

/// Per-strategy attribution plus every promotion/rollback decision
/// since `since`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategiesSection {
    pub attribution: Vec<strategy::StrategyPnL>,
    pub promotion_changes: Vec<PromotionChange>,
}

/// Reads every `strategy_attribution`/`promotion`/`rollback` row
/// written since `since`. A row of one of these three kinds whose
/// `summary` does not decode as the type its own kind promises is a
/// real `ReportError::BadRow`, never silently skipped — unlike a
/// report row of a *different* kind entirely, which this function
/// ignores the same way `portfolio::snapshot::snapshots_since` already
/// does.
pub fn build_strategies_section(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> ReportResult<StrategiesSection> {
    let rows = store.reports_since(since)?;

    let mut attribution = Vec::new();
    let mut promotion_changes = Vec::new();

    for row in rows {
        match row.kind.as_str() {
            STRATEGY_ATTRIBUTION_KIND => {
                let pnl: strategy::StrategyPnL = serde_json::from_str(&row.summary)
                    .map_err(|e| ReportError::BadRow(format!("{}: {e}", row.id)))?;
                attribution.push(pnl);
            }
            PROMOTION_KIND => {
                let promotion: promote::Promotion = serde_json::from_str(&row.summary)
                    .map_err(|e| ReportError::BadRow(format!("{}: {e}", row.id)))?;
                promotion_changes.push(PromotionChange::Promoted(promotion));
            }
            ROLLBACK_KIND => {
                let rollback: promote::Rollback = serde_json::from_str(&row.summary)
                    .map_err(|e| ReportError::BadRow(format!("{}: {e}", row.id)))?;
                promotion_changes.push(PromotionChange::RolledBack(rollback));
            }
            _ => continue,
        }
    }

    Ok(StrategiesSection {
        attribution,
        promotion_changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::{StrategyId, UsdMicros};

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("strategies.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn a_strategy_attribution_row_round_trips() {
        let (_dir, db) = open_store();
        let pnl = strategy::StrategyPnL {
            strategy_id: StrategyId::new(),
            realized_usd_micros: UsdMicros(5_000_000),
            trade_count: 3,
        };
        strategy::record_pnl(&db, &pnl).unwrap();

        let section =
            build_strategies_section(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert_eq!(section.attribution.len(), 1);
        assert_eq!(section.attribution[0].strategy_id, pnl.strategy_id);
    }

    #[test]
    fn a_report_row_of_an_unrelated_kind_is_ignored() {
        let (_dir, db) = open_store();
        let foreign = storage::ReportRow {
            id: "other".to_string(),
            kind: "portfolio_snapshot".to_string(),
            generated_at: Utc::now(),
            summary: "not a strategy row".to_string(),
            value_usd_micros: 0,
        };
        storage::Store::put_report(&db, &foreign).unwrap();

        let section =
            build_strategies_section(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert!(section.attribution.is_empty());
        assert!(section.promotion_changes.is_empty());
    }
}
