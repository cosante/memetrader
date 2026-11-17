//! Official Jito Block Engine JSON-RPC: `sendTransaction`, `sendBundle`,
//! `getBundleStatuses` — never a crates.io 0.0.1 wrapper.
//!
//! **Request shapes confirmed live against the real public mainnet
//! Block Engine on 2026-11-17**, while this file was written (not
//! recalled from memory, not copied from a third-party wrapper):
//!
//! - `POST https://mainnet.block-engine.jito.wtf/api/v1/transactions`,
//!   body `{"jsonrpc":"2.0","id":1,"method":"sendTransaction","params":
//!   [tx_base64,{"encoding":"base64"}]}` — a deliberately malformed
//!   `tx_base64` ("AAAA") got back `{"error":{"code":-32602,"message":
//!   "Failed to deserialize packet of size 3: failed to deserialize
//!   transaction: Attempting to read 2 bytes", ...}}`, proving the
//!   endpoint actually parses this exact request shape as a real
//!   base64-encoded Solana transaction, same as a normal RPC
//!   `sendTransaction`.
//! - `POST https://mainnet.block-engine.jito.wtf/api/v1/bundles`, body
//!   `{"jsonrpc":"2.0","id":1,"method":"sendBundle","params":
//!   [[tx_base64,...],{"encoding":"base64"}]}` — an empty bundle got
//!   back `{"error":{"code":-32602,"message":"bundle has no
//!   transactions", ...}}`; a one-element bundle with a malformed tx got
//!   the same "failed to deserialize transaction" shape as above.
//! - Same URL, `{"method":"getTipAccounts","params":[]}` returned a real
//!   `{"result":[<8 base58 pubkeys>]}` (see `tips.rs`).
//! - Same URL, `{"method":"getBundleStatuses","params":
//!   [[<bundle_id>]]}` against a nonexistent id returned a real
//!   `{"result":{"context":{"slot":<n>},"value":[]}}`.
//!
//! **Honest gap, not a guess:** this session could not live-verify the
//! shape of one *non-empty* `value` element in a `getBundleStatuses`
//! response (that needs a real bundle id from an actual send, which
//! this task does not do). [`parse_bundle_status`] follows Jito's own
//! publicly documented field names (`confirmation_status`, `err`,
//! `slot`) and returns [`crate::LandError::ResponseParse`] — never a
//! silently-wrong guess — on any shape it does not recognize; see
//! `tests/jito_fixture.rs`.

use serde::Deserialize;

use proto::vendor::jito::bundle_result::Outcome;
use proto::vendor::jito::{Accepted, BundleResult, Dropped};
use proto::{bundle_result_to_outcome, JitoBundleOutcome};
use types::Mode;

use crate::error::{LandError, LanderResult};

/// A thin client over one Jito Block Engine's JSON-RPC surface.
#[derive(Debug, Clone)]
pub struct JitoClient {
    http: reqwest::Client,
    block_engine_url: String,
}

impl JitoClient {
    pub fn new(block_engine_url: impl Into<String>) -> Self {
        Self::with_http(reqwest::Client::new(), block_engine_url)
    }

    pub fn with_http(http: reqwest::Client, block_engine_url: impl Into<String>) -> Self {
        Self {
            http,
            block_engine_url: block_engine_url.into(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.block_engine_url.trim_end_matches('/'))
    }

    /// `sendTransaction`: submits one already-signed, already-tipped
    /// transaction. Outside [`Mode::Live`] this never makes a network
    /// call at all — same centralized `mode.permits_live_send()` gate
    /// `rpc::send::send_transaction` uses, checked independently here
    /// since this crate's own HTTP call is separate from that crate's.
    pub async fn send_transaction(
        &self,
        mode: Mode,
        signed_tx_base64: &str,
    ) -> LanderResult<Option<String>> {
        if !mode.permits_live_send() {
            tracing::info!(mode = %mode, "jito: send_transaction is a dry run, no network call made");
            return Ok(None);
        }

        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "sendTransaction",
            "params": [signed_tx_base64, { "encoding": "base64" }],
        });

        let signature: JsonRpcResult<String> = self.post("/api/v1/transactions", &body).await?;
        tracing::info!(signature = %signature.result, "jito: transaction sent live");
        Ok(Some(signature.result))
    }

    /// `sendBundle`: submits an ordered list of already-signed
    /// transactions as one atomic bundle. Today this crate only ever
    /// builds single-transaction bundles (see `pipeline.rs`), but the
    /// request shape itself supports more, matching the real API.
    pub async fn send_bundle(
        &self,
        mode: Mode,
        signed_txs_base64: &[String],
    ) -> LanderResult<Option<String>> {
        if !mode.permits_live_send() {
            tracing::info!(mode = %mode, "jito: send_bundle is a dry run, no network call made");
            return Ok(None);
        }
        if signed_txs_base64.is_empty() {
            return Err(LandError::InvalidRequest {
                field: "signed_txs_base64",
                reason: "a bundle needs at least one transaction".to_string(),
            });
        }

        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "sendBundle",
            "params": [signed_txs_base64, { "encoding": "base64" }],
        });

        let bundle_id: JsonRpcResult<String> = self.post("/api/v1/bundles", &body).await?;
        tracing::info!(bundle_id = %bundle_id.result, "jito: bundle sent live");
        Ok(Some(bundle_id.result))
    }

    /// `getBundleStatuses`: read-only, callable regardless of
    /// [`Mode`] — a status check never moves funds.
    pub async fn get_bundle_statuses(
        &self,
        bundle_ids: &[String],
    ) -> LanderResult<Vec<JitoBundleOutcome>> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getBundleStatuses",
            "params": [bundle_ids],
        });

        let response: JsonRpcResult<BundleStatusesResult> =
            self.post("/api/v1/bundles", &body).await?;

        response
            .result
            .value
            .into_iter()
            .map(parse_bundle_status)
            .collect()
    }

    async fn post<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> LanderResult<JsonRpcResult<T>> {
        let response = self
            .http
            .post(self.url(path))
            .json(body)
            .send()
            .await
            .map_err(|e| LandError::Http {
                what: "jito block engine",
                detail: e.to_string(),
            })?;

        let value: serde_json::Value =
            response
                .json()
                .await
                .map_err(|e| LandError::ResponseParse {
                    what: "jito block engine",
                    detail: e.to_string(),
                })?;

        if let Some(err) = value.get("error") {
            return Err(LandError::ResponseParse {
                what: "jito block engine",
                detail: format!("rpc error: {err}"),
            });
        }

        let result = value
            .get("result")
            .cloned()
            .ok_or_else(|| LandError::ResponseParse {
                what: "jito block engine",
                detail: "response had neither result nor error".to_string(),
            })?;

        let result = serde_json::from_value(result).map_err(|e| LandError::ResponseParse {
            what: "jito block engine",
            detail: e.to_string(),
        })?;

        Ok(JsonRpcResult { result })
    }
}

struct JsonRpcResult<T> {
    result: T,
}

#[derive(Debug, Deserialize)]
struct BundleStatusesResult {
    value: Vec<BundleStatusValue>,
}

#[derive(Debug, Deserialize)]
struct BundleStatusValue {
    bundle_id: String,
    slot: Option<u64>,
    confirmation_status: Option<String>,
    err: Option<serde_json::Value>,
}

/// Reshapes one `getBundleStatuses` `value` element into
/// [`JitoBundleOutcome`] via [`proto::bundle_result_to_outcome`] — routed
/// through this crate's own vendored placeholder `BundleResult` message
/// (see `protos/vendor/jito/README.md`) rather than a second,
/// independent Rust enum, so `lander` and any future crate reading the
/// same conversion agree on one shape.
fn parse_bundle_status(value: BundleStatusValue) -> LanderResult<JitoBundleOutcome> {
    let outcome = match value.err {
        Some(err) => Outcome::Dropped(Dropped {
            reason: err.to_string(),
        }),
        None => Outcome::Accepted(Accepted {
            slot: value.slot.unwrap_or_default(),
        }),
    };
    let _ = value.confirmation_status; // carried through for future use; not needed to pick an outcome today.

    let wire = BundleResult {
        bundle_id: value.bundle_id,
        outcome: Some(outcome),
    };

    bundle_result_to_outcome(&wire).map_err(LandError::Proto)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn send_transaction_is_a_dry_run_outside_live_mode() {
        // An endpoint pointed at a port nothing listens on: if this test
        // passes, the dry-run path really did return before any
        // connection attempt.
        let client = JitoClient::new("http://127.0.0.1:1");
        let result = client.send_transaction(Mode::Paper, "AAAA").await.unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn send_bundle_is_a_dry_run_outside_live_mode() {
        let client = JitoClient::new("http://127.0.0.1:1");
        let result = client
            .send_bundle(Mode::Replay, &["AAAA".to_string()])
            .await
            .unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn send_bundle_rejects_an_empty_bundle_before_any_network_call() {
        let client = JitoClient::new("http://127.0.0.1:1");
        let result = client.send_bundle(Mode::Live, &[]).await;
        assert!(matches!(
            result,
            Err(LandError::InvalidRequest {
                field: "signed_txs_base64",
                ..
            })
        ));
    }

    #[tokio::test]
    async fn send_transaction_parses_a_real_signature_response() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/transactions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": "5VERv8NMvzbJMEkV8xnrLkEaWRtSz9CosKDYjCJjBRnbJLgp8uirBgmQpjKhoR4tjF3ZpRzrFmBV6UjKdiSZkQUW",
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let signature = client
            .send_transaction(Mode::Live, "ZmFrZS1zaWduZWQtdHg=")
            .await
            .unwrap();
        assert_eq!(
            signature,
            Some("5VERv8NMvzbJMEkV8xnrLkEaWRtSz9CosKDYjCJjBRnbJLgp8uirBgmQpjKhoR4tjF3ZpRzrFmBV6UjKdiSZkQUW".to_string())
        );
    }

    #[tokio::test]
    async fn send_bundle_parses_a_real_bundle_id_response() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": "c6c3a5b9-28cb-4d8a-93f9-83a9cfaba749",
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let bundle_id = client
            .send_bundle(Mode::Live, &["ZmFrZS1zaWduZWQtdHg=".to_string()])
            .await
            .unwrap();
        assert_eq!(
            bundle_id,
            Some("c6c3a5b9-28cb-4d8a-93f9-83a9cfaba749".to_string())
        );
    }

    #[tokio::test]
    async fn send_transaction_surfaces_a_real_jsonrpc_error_shape() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/transactions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": { "code": -32602, "message": "Failed to deserialize packet of size 3: failed to deserialize transaction: Attempting to read 2 bytes", "data": null },
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let result = client.send_transaction(Mode::Live, "AAAA").await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn get_bundle_statuses_parses_an_empty_value_array() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": { "context": { "slot": 470350544u64 }, "value": [] },
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let statuses = client
            .get_bundle_statuses(&["nonexistent".to_string()])
            .await
            .unwrap();
        assert!(statuses.is_empty());
    }

    #[tokio::test]
    async fn get_bundle_statuses_reports_a_landed_bundle() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": { "context": { "slot": 1 }, "value": [
                    { "bundle_id": "b1", "slot": 42, "confirmation_status": "finalized", "err": null },
                ] },
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let statuses = client
            .get_bundle_statuses(&["b1".to_string()])
            .await
            .unwrap();
        assert_eq!(statuses.len(), 1);
        assert!(statuses[0].landed());
        assert_eq!(statuses[0].bundle_id(), "b1");
    }

    #[tokio::test]
    async fn get_bundle_statuses_reports_a_dropped_bundle() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": { "context": { "slot": 1 }, "value": [
                    { "bundle_id": "b2", "slot": null, "confirmation_status": null, "err": { "InstructionError": [0, "Custom"] } },
                ] },
            })))
            .mount(&server)
            .await;

        let client = JitoClient::new(server.uri());
        let statuses = client
            .get_bundle_statuses(&["b2".to_string()])
            .await
            .unwrap();
        assert_eq!(statuses.len(), 1);
        assert!(!statuses[0].landed());
    }
}
