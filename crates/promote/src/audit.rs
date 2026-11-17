//! Every promotion and rollback decision is written to `storage`'s
//! `reports` table as one row each — the same collection
//! `strategy::attribution::record_pnl` and `alpha::experiments` already
//! write to (see `storage`'s own doc comment: "denormalized report rows
//! for `report`/`promote`"). This module never constructs a `redb`
//! handle itself; it only calls `storage::Store::put_report` through the
//! object-safe trait, same as every other crate that touches storage.

use chrono::Utc;
use storage::{ReportRow, Store};

use crate::error::PromoteResult;
use crate::{Promotion, Rollback};

pub fn record_promotion(store: &dyn Store, promotion: &Promotion) -> PromoteResult<()> {
    let summary = serde_json::to_string(promotion)?;
    store.put_report(&ReportRow {
        id: format!("promotion:{}", promotion.id.0),
        kind: "promotion".to_string(),
        generated_at: Utc::now(),
        summary,
        value_usd_micros: promotion.evidence.paper_pnl_usd_micros.0,
    })?;
    tracing::info!(
        slot = %promotion.slot,
        target_mode = %promotion.target_mode,
        mean_walk_forward_ic = promotion.evidence.mean_walk_forward_ic,
        "promote: audit row written for promotion {}",
        promotion.id.0,
    );
    Ok(())
}

/// Records the rollback itself, plus the demoted strategy's final
/// realized P&L as a real `strategy::StrategyPnL` attribution row (via
/// `strategy::record_pnl`) — a rollback is exactly the moment a slot's
/// occupant stops accruing attribution, so this is the natural place to
/// close out that number rather than leaving it to whatever crate
/// decided the drawdown breach occurred.
pub fn record_rollback(
    store: &dyn Store,
    rollback: &Rollback,
    final_pnl: &strategy::StrategyPnL,
) -> PromoteResult<()> {
    let summary = serde_json::to_string(rollback)?;
    store.put_report(&ReportRow {
        id: format!(
            "rollback:{}:{}",
            rollback.slot.as_str(),
            rollback.at.timestamp_micros()
        ),
        kind: "rollback".to_string(),
        generated_at: Utc::now(),
        summary,
        value_usd_micros: final_pnl.realized_usd_micros.0,
    })?;
    strategy::record_pnl(store, final_pnl)?;
    tracing::warn!(
        slot = %rollback.slot,
        rolled_back_from = %rollback.rolled_back_from,
        rolled_back_to = ?rollback.rolled_back_to,
        reason = %rollback.reason,
        "promote: audit row written for rollback",
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::champion::Slot;
    use crate::PromotionId;
    use chrono::Utc as UtcNow;
    use types::UsdMicros;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = storage::open(dir.path().join("audit.redb")).expect("open store");
        (dir, db)
    }

    fn sample_promotion() -> Promotion {
        Promotion {
            id: PromotionId::new(),
            slot: Slot::Scalp,
            evidence: crate::CandidateEvidence {
                alpha_id: types::AlphaId::new(),
                strategy_id: types::StrategyId::new(),
                mean_walk_forward_ic: 0.2,
                paper_pnl_usd_micros: UsdMicros(1_000_000),
                trade_count: 50,
                max_drawdown: 0.05,
            },
            target_mode: types::Mode::Paper,
            decided_at: UtcNow::now(),
        }
    }

    #[test]
    fn a_promotion_writes_one_report_row() {
        let (_dir, db) = open_store();
        let promotion = sample_promotion();
        record_promotion(&db, &promotion).expect("record promotion");
        let rows = db
            .reports_since(UtcNow::now() - chrono::Duration::minutes(1))
            .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "promotion");
    }

    #[test]
    fn a_rollback_writes_a_report_row_and_a_strategy_attribution_row() {
        let (_dir, db) = open_store();
        let promotion = sample_promotion();
        let rollback = crate::rollback::build(
            Slot::Scalp,
            &crate::champion::ChampionRecord {
                alpha_id: promotion.evidence.alpha_id,
                strategy_id: promotion.evidence.strategy_id,
                evidence: promotion.evidence.clone(),
                promoted_at: promotion.decided_at,
            },
            None,
            "max drawdown breached",
        );
        let pnl = strategy::StrategyPnL {
            strategy_id: promotion.evidence.strategy_id,
            realized_usd_micros: UsdMicros(-500_000),
            trade_count: promotion.evidence.trade_count,
        };
        record_rollback(&db, &rollback, &pnl).expect("record rollback");
        let rows = db
            .reports_since(UtcNow::now() - chrono::Duration::minutes(1))
            .expect("rows");
        let kinds: Vec<&str> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert!(kinds.contains(&"rollback"));
        assert!(kinds.contains(&"strategy_attribution"));
    }
}
