//! preflight `simulateTransaction` wrapper.
//!
//! Simulation never moves funds, so unlike `send.rs` this is callable in
//! every [`types::Mode`] — a `Paper`/`Replay` strategy still benefits
//! from a real preflight check against real current chain state, it
//! just never follows it up with a real send.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::RpcResult;
use crate::pool::Pool;

/// Outcome of `simulateTransaction` against one endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimResult {
    pub endpoint: String,
    pub success: bool,
    pub logs: Vec<String>,
    pub units_consumed: Option<u64>,
    pub error: Option<String>,
}

#[async_trait]
pub trait Simulator: Send + Sync {
    async fn simulate_transaction(&self, signed_tx_base64: &str) -> RpcResult<SimResult>;
}

pub(crate) async fn simulate_transaction(
    pool: &Pool,
    signed_tx_base64: &str,
) -> RpcResult<SimResult> {
    let params = serde_json::json!([
        signed_tx_base64,
        { "encoding": "base64", "sigVerify": false, "replaceRecentBlockhash": true },
    ]);
    let (endpoint, result) = pool
        .call_with_failover("simulateTransaction", params)
        .await?;
    Ok(parse_sim_result(endpoint, &result))
}

fn parse_sim_result(endpoint: String, value: &serde_json::Value) -> SimResult {
    let inner = value.get("value").unwrap_or(value);
    let err = inner
        .get("err")
        .filter(|e| !e.is_null())
        .map(|e| e.to_string());
    let logs: Vec<String> = inner
        .get("logs")
        .and_then(|l| l.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let units_consumed = inner
        .get("unitsConsumed")
        .and_then(serde_json::Value::as_u64);

    SimResult {
        endpoint,
        success: err.is_none(),
        logs,
        units_consumed,
        error: err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A representative `simulateTransaction` response body, the shape
    /// `tests/sim_fixture.rs` also exercises end to end through a mock
    /// HTTP server.
    fn success_fixture() -> serde_json::Value {
        serde_json::json!({
            "context": { "slot": 1234 },
            "value": {
                "err": null,
                "logs": ["Program 11111111111111111111111111111111 invoke [1]", "Program 11111111111111111111111111111111 success"],
                "unitsConsumed": 450,
            }
        })
    }

    #[test]
    fn parses_a_successful_simulation() {
        let sim = parse_sim_result("primary".to_string(), &success_fixture());
        assert!(sim.success);
        assert_eq!(sim.units_consumed, Some(450));
        assert_eq!(sim.logs.len(), 2);
        assert!(sim.error.is_none());
    }

    #[test]
    fn parses_a_failed_simulation() {
        let fixture = serde_json::json!({
            "value": { "err": { "InstructionError": [0, "Custom"] }, "logs": [], "unitsConsumed": 0 }
        });
        let sim = parse_sim_result("primary".to_string(), &fixture);
        assert!(!sim.success);
        assert!(sim.error.is_some());
    }
}
