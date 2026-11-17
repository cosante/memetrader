//! Paper ledger used as a live-adjacent replay: records one real,
//! already cost-adjusted return per executed trade, in order, so
//! [`crate::BacktestReport::from_trade_returns`] sees exactly the same
//! shape of data a `papertrade`-style live loop would hand it.

use serde::{Deserialize, Serialize};

use crate::cost::CostModel;
use crate::report::BacktestReport;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PaperLedger {
    trade_returns: Vec<f64>,
}

impl PaperLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one trade's raw return after `cost_model`'s round-trip
    /// cost has been subtracted from it.
    pub fn record(&mut self, raw_return: f64, cost_model: &CostModel) {
        self.trade_returns
            .push(cost_model.apply_to_return(raw_return));
    }

    pub fn trade_returns(&self) -> &[f64] {
        &self.trade_returns
    }

    pub fn report(&self) -> BacktestReport {
        BacktestReport::from_trade_returns(&self.trade_returns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_trades_already_have_costs_applied() {
        let mut ledger = PaperLedger::new();
        let model = CostModel {
            fee_bps: 50,
            tip_bps: 0,
            impact_bps: 0,
        };
        ledger.record(0.0, &model);
        assert!(ledger.trade_returns()[0] < 0.0);
    }

    #[test]
    fn the_report_reflects_every_recorded_trade() {
        let mut ledger = PaperLedger::new();
        let model = CostModel::zero();
        ledger.record(0.1, &model);
        ledger.record(-0.05, &model);
        let report = ledger.report();
        assert_eq!(report.trade_count, 2);
    }
}
