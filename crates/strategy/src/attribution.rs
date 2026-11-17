//! Per-strategy PnL attribution, written to `storage` as one
//! `"strategy_attribution"` report row per call.

use chrono::Utc;

use storage::{ReportRow, Store};

use crate::error::StrategyResult;
use crate::StrategyPnL;

pub fn record_pnl(store: &dyn Store, pnl: &StrategyPnL) -> StrategyResult<()> {
    let summary = serde_json::to_string(pnl)?;
    store.put_report(&ReportRow {
        id: format!("strategy_attribution:{}", pnl.strategy_id),
        kind: "strategy_attribution".to_string(),
        generated_at: Utc::now(),
        summary,
        value_usd_micros: pnl.realized_usd_micros.0,
    })?;
    Ok(())
}
