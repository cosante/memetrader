//! Thin wrapper over `rpc::Simulator::simulate_transaction` — the one
//! place this crate actually calls `simulateTransaction`.
//!
//! **Sig-verify is fixed off, not a caller option, by design inherited
//! from `rpc`:** `rpc::simulate::simulate_transaction` always sends
//! `{"sigVerify": false, "replaceRecentBlockhash": true}` so a preflight
//! check never fails on a now-stale blockhash the caller signed against a
//! few seconds ago — the standard pattern real trading bots use for a
//! pre-send sanity check. A `sigVerify: true` path (useful for "would
//! this exact signature actually be accepted") is a real, named follow-up
//! this module does not build: it would need a small, additive change to
//! `rpc::simulate` itself (an already-shipped, already-tested crate) to
//! thread a `sig_verify: bool` through `Pool::call_with_failover`'s
//! params, which this task did not touch rather than churn a finished
//! crate for a feature nothing downstream needs yet. See `README.md`.

pub use rpc::{RpcResult, SimResult};

/// Runs `simulateTransaction` for `signed_tx_base64` against `pool`.
pub async fn simulate(pool: &dyn rpc::Simulator, signed_tx_base64: &str) -> RpcResult<SimResult> {
    pool.simulate_transaction(signed_tx_base64).await
}

#[cfg(test)]
mod tests {
    use super::*;

    use rpc::{Endpoint, Pool, RpcKind};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn simulate_forwards_to_the_pool_and_parses_a_real_response_shape() {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "context": { "slot": 42 },
                    "value": {
                        "err": null,
                        "logs": ["Program 11111111111111111111111111111111 success"],
                        "unitsConsumed": 321,
                    },
                },
            })))
            .mount(&server)
            .await;

        let pool = Pool::new(vec![Endpoint::new(
            "primary",
            server.uri(),
            None,
            RpcKind::Local,
            0,
        )]);

        let result = simulate(&pool, "ZmFrZS1zaWduZWQtdHg=")
            .await
            .expect("mock server responds");

        assert!(result.success);
        assert_eq!(result.units_consumed, Some(321));
    }

    #[tokio::test]
    async fn simulate_surfaces_a_program_error_instead_of_treating_it_as_success() {
        let server = MockServer::start().await;

        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "context": { "slot": 42 },
                    "value": {
                        "err": { "InstructionError": [0, "Custom"] },
                        "logs": [],
                        "unitsConsumed": 0,
                    },
                },
            })))
            .mount(&server)
            .await;

        let pool = Pool::new(vec![Endpoint::new(
            "primary",
            server.uri(),
            None,
            RpcKind::Local,
            0,
        )]);

        let result = simulate(&pool, "ZmFrZS1zaWduZWQtdHg=")
            .await
            .expect("mock server responds");

        assert!(!result.success);
        assert!(result.error.is_some());
    }
}
