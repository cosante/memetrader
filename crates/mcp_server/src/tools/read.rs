//! `get_policy_public`, `get_pnl`, `get_positions`, `get_ledger`,
//! `get_audit_tail`, `get_strategies`, `explain_action` — every
//! read-only tool. None of these take a `dry_run` field (there is
//! nothing to run); none of them can raise a cap, clear the kill
//! switch, or export a key.

use chrono::{DateTime, Utc};

use crate::error::McpResult;

/// `get_policy_public`: the one secret-free policy view, per
/// `policy::public_view::to_public_view`.
pub fn get_policy_public(
    snapshot: &dyn policy::PolicySnapshot,
    kill_switch_engaged: bool,
) -> types::PublicPolicyView {
    policy::public_view::to_public_view(snapshot, kill_switch_engaged)
}

/// `get_pnl`: trading P&L section, via `report::pnl`.
pub fn get_pnl(portfolio: &dyn portfolio::PortfolioView) -> McpResult<report::PnlSection> {
    Ok(report::pnl::build_pnl_section(portfolio)?)
}

/// `get_positions`: every currently open position, as-is from
/// `positions::PositionManager` — no filtering, no re-sizing.
pub fn get_positions(
    positions: &dyn positions::PositionManager,
) -> Vec<positions::ManagedPosition> {
    positions.open_positions()
}

/// `get_ledger`: every monetization line's expected/booked totals
/// since `since`, including lines with zero activity.
pub fn get_ledger(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> McpResult<Vec<report::LineTotals>> {
    Ok(report::lines::build_lines_section(store, since)?)
}

/// `get_audit_tail`: the most recent `limit` report rows of any kind
/// (promotions, rollbacks, strategy attribution, portfolio snapshots,
/// social drafts, ...) since `since` — a raw tail, not filtered to one
/// kind, since the owner/agent audit view wants everything in order.
pub fn get_audit_tail(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
    limit: usize,
) -> McpResult<Vec<storage::ReportRow>> {
    let mut rows = store.reports_since(since)?;
    rows.sort_by_key(|r| r.generated_at);
    if rows.len() > limit {
        rows = rows.split_off(rows.len() - limit);
    }
    Ok(rows)
}

/// `get_strategies`: per-strategy attribution plus every
/// promotion/rollback decision since `since`, via
/// `report::strategies::build_strategies_section`. Not wired into the
/// stdio `ToolName` surface (FP-34's named tool list predates
/// FP-40's dashboard strategies page, and no other agent-facing
/// caller has asked for this yet) — a direct Rust function the `api`
/// crate's `/v1/tools/get_strategies` route (added alongside FP-40,
/// see that crate's `routes.rs` deviation 5) and the dashboard call,
/// same `ReportError -> McpError` conversion `get_ledger`/`get_pnl`
/// already use via `?`.
pub fn get_strategies(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> McpResult<report::StrategiesSection> {
    Ok(report::strategies::build_strategies_section(store, since)?)
}

/// `explain_action`: wraps an already-produced `types::Explanation` —
/// this tool never computes a new explanation itself, it only hands
/// back whatever the caller (a strategy signal, a sizing decision, a
/// promotion gate) already attached. Kept as a tool (not just a field
/// an agent reads off the other response) so a shell/CLI caller who
/// only has an id can ask for the explanation by itself.
pub fn explain_action(explanation: types::Explanation) -> types::Explanation {
    explanation
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn get_policy_public_never_leaks_a_kill_switch_path() {
        let policy = policy::Policy {
            mode: types::Mode::Paper,
            kill_switch_path: "/tmp/does-not-matter".into(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        let view = get_policy_public(&policy, false);
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("does-not-matter"));
    }

    #[test]
    fn get_pnl_reads_real_portfolio_state() {
        let portfolio = portfolio::DefaultPortfolio::new(
            Arc::new(positions::DefaultPositionManager::new()),
            types::UsdMicros::from_usd(42.0).unwrap(),
        );
        let section = get_pnl(&portfolio).unwrap();
        assert_eq!(
            section.cash_usd_micros,
            types::UsdMicros::from_usd(42.0).unwrap()
        );
    }

    #[test]
    fn get_positions_reflects_the_real_position_manager() {
        let manager = positions::DefaultPositionManager::new();
        assert!(get_positions(&manager).is_empty());
    }

    #[test]
    fn get_audit_tail_respects_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("audit.redb")).unwrap();
        for i in 0..5 {
            storage::Store::put_report(
                &db,
                &storage::ReportRow {
                    id: format!("row-{i}"),
                    kind: "test".to_string(),
                    generated_at: Utc::now(),
                    summary: "x".to_string(),
                    value_usd_micros: 0,
                },
            )
            .unwrap();
        }
        let tail = get_audit_tail(&db, Utc::now() - chrono::Duration::minutes(1), 3).unwrap();
        assert_eq!(tail.len(), 3);
    }

    #[test]
    fn get_strategies_reads_a_real_attribution_row() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("strategies.redb")).unwrap();
        let pnl = strategy::StrategyPnL {
            strategy_id: types::StrategyId::new(),
            realized_usd_micros: types::UsdMicros::from_usd(12.0).unwrap(),
            trade_count: 2,
        };
        strategy::record_pnl(&db, &pnl).unwrap();

        let section = get_strategies(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert_eq!(section.attribution.len(), 1);
        assert_eq!(section.attribution[0].strategy_id, pnl.strategy_id);
        assert!(section.promotion_changes.is_empty());
    }
}
