//! [`SimReport`]: the shape attached to `ToolResult.simulation` for every
//! would-be or actually-sent action. [`SimFail`] and [`WouldSend`] are
//! this crate's own richer cousins of `types::SimulationOutcome` — that
//! type stays the generic, venue-agnostic shape every tool returns;
//! `SimReport` is the detailed version `simulate`'s own callers (and
//! tests) work with before it gets folded down into a
//! `types::SimulationOutcome` for the envelope.

use serde::{Deserialize, Serialize};

use crate::fees::FeeReport;
use crate::honeypot::HoneypotVerdict;
use crate::slippage::SlippageReport;

/// Whether, under this one simulated request, an actual send would be
/// attempted. Mirrors `types::Mode::permits_live_send`, but also accounts
/// for this crate's own veto (a failed simulation, excess slippage, or a
/// detected honeypot all force `allowed: false` regardless of mode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WouldSend {
    pub allowed: bool,
    pub reason: String,
}

impl WouldSend {
    pub fn yes(reason: impl Into<String>) -> Self {
        Self {
            allowed: true,
            reason: reason.into(),
        }
    }

    pub fn no(reason: impl Into<String>) -> Self {
        Self {
            allowed: false,
            reason: reason.into(),
        }
    }
}

/// A real, specific reason a simulated trade would not succeed (or should
/// not be trusted) if actually sent. Distinct from [`crate::error::SimError`]:
/// a `SimFail` is a *successful* simulation run that honestly reports a bad
/// outcome, not this crate failing to produce a report at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SimFail {
    /// `simulateTransaction` itself returned a program/runtime error.
    RpcError { message: String },
    /// The post-buy simulated sell-back failed, or looked unsellable.
    Honeypot { detail: String },
    /// Realized (or worst-case) slippage exceeded the caller's
    /// `max_slippage_bps`.
    SlippageExceeded { allowed_bps: u32, realized_bps: i64 },
}

/// The full simulation report: RPC outcome, slippage, itemized fees, an
/// optional honeypot probe verdict, and the resulting would-send decision.
/// This is the value `tests/buy_fixture.rs`, `tests/honeypot_fixture.rs`,
/// and `tests/fee_line.rs` each assert one slice of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimReport {
    pub would_send: WouldSend,
    pub rpc_success: bool,
    pub logs: Vec<String>,
    pub units_consumed: Option<u64>,
    pub slippage: Option<SlippageReport>,
    pub fees: FeeReport,
    pub honeypot: Option<HoneypotVerdict>,
    pub fail: Option<SimFail>,
    pub notes: Vec<String>,
}

impl SimReport {
    /// True only when nothing this report observed would block a real
    /// send: the RPC simulation itself succeeded, slippage (if evaluated)
    /// stayed in tolerance, and the honeypot probe (if run) came back
    /// sellable.
    pub fn is_clean(&self) -> bool {
        self.rpc_success && self.fail.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn would_send_yes_is_allowed() {
        let w = WouldSend::yes("preflight passed");
        assert!(w.allowed);
    }

    #[test]
    fn would_send_no_is_not_allowed() {
        let w = WouldSend::no("rpc simulation failed");
        assert!(!w.allowed);
    }

    fn clean_report() -> SimReport {
        SimReport {
            would_send: WouldSend::yes("ok"),
            rpc_success: true,
            logs: vec![],
            units_consumed: Some(1_000),
            slippage: None,
            fees: FeeReport::default(),
            honeypot: None,
            fail: None,
            notes: vec![],
        }
    }

    #[test]
    fn a_report_with_no_fail_and_a_successful_rpc_run_is_clean() {
        assert!(clean_report().is_clean());
    }

    #[test]
    fn a_report_with_a_fail_reason_is_never_clean_even_if_rpc_succeeded() {
        let mut report = clean_report();
        report.fail = Some(SimFail::SlippageExceeded {
            allowed_bps: 100,
            realized_bps: 500,
        });
        assert!(!report.is_clean());
    }
}
