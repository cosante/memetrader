//! An optional local stand-in for `rpc::Simulator`, usable only when the
//! caller has explicitly registered a fixture for the exact transaction
//! being simulated. **Not a BPF VM or local bank** — this never executes
//! a real program, it only replays a canned [`rpc::SimResult`] the caller
//! already decided a given transaction should produce. Its purpose is to
//! let this crate's own slippage/fee/honeypot logic run deterministically
//! in a dev loop or an offline test without a live or mock RPC endpoint;
//! anything that actually needs real on-chain state still goes through
//! `rpc_sim.rs`.

use std::collections::HashMap;

use async_trait::async_trait;

use rpc::{RpcError, RpcResult, SimResult};

/// A map of exact `signed_tx_base64` string to the canned [`SimResult`] it
/// should produce. Implements `rpc::Simulator` so it can substitute for a
/// real `rpc::Pool` anywhere this crate (or its tests) accepts
/// `&dyn rpc::Simulator`.
#[derive(Debug, Default, Clone)]
pub struct FixtureBank {
    fixtures: HashMap<String, SimResult>,
}

impl FixtureBank {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers (or replaces) the fixture for one exact transaction.
    pub fn with_fixture(mut self, signed_tx_base64: impl Into<String>, result: SimResult) -> Self {
        self.fixtures.insert(signed_tx_base64.into(), result);
        self
    }
}

#[async_trait]
impl rpc::Simulator for FixtureBank {
    /// Returns the fixture registered for `signed_tx_base64`, if any.
    /// An unregistered transaction is a real error, not a silent default
    /// success — reuses [`RpcError::AllEndpointsFailed`] (no "fixture not
    /// found" variant exists in `rpc::RpcError`, and adding one there
    /// would be out of scope for this crate) with an attempt string that
    /// names the actual cause so it is never confused with a real network
    /// failure in a log line.
    async fn simulate_transaction(&self, signed_tx_base64: &str) -> RpcResult<SimResult> {
        self.fixtures
            .get(signed_tx_base64)
            .cloned()
            .ok_or_else(|| RpcError::AllEndpointsFailed {
                attempts: vec![format!(
                    "local::FixtureBank: no fixture registered for this transaction (len {})",
                    signed_tx_base64.len()
                )],
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpc::Simulator;

    fn ok_result() -> SimResult {
        SimResult {
            endpoint: "fixture".to_string(),
            success: true,
            logs: vec!["Program log: fixture".to_string()],
            units_consumed: Some(1),
            error: None,
        }
    }

    #[tokio::test]
    async fn a_registered_fixture_is_returned_for_its_exact_transaction() {
        let bank = FixtureBank::new().with_fixture("tx-a", ok_result());
        let result = bank
            .simulate_transaction("tx-a")
            .await
            .expect("fixture exists");
        assert!(result.success);
    }

    #[tokio::test]
    async fn an_unregistered_transaction_is_a_real_error_not_a_default_success() {
        let bank = FixtureBank::new().with_fixture("tx-a", ok_result());
        let err = bank.simulate_transaction("tx-b").await;
        assert!(err.is_err());
    }
}
