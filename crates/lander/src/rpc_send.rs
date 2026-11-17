//! Multi-RPC **race** send.
//!
//! Distinct from `rpc::Pool::send_transaction` (`rpc::send`), which
//! tries endpoints in sequence, failing over to the next only after the
//! previous one errors (`Pool::call_with_failover`'s job, shared with
//! every other RPC method in that crate). A real "send to every RPC at
//! once, take whichever lands first" race is a different, genuinely
//! concurrent send pattern — the standard technique real trading bots
//! use to maximize the odds one of several RPCs actually relays a
//! transaction to the current leader in time.
//!
//! This module therefore builds its own `sendTransaction` JSON-RPC call
//! directly against each configured endpoint's `http_url()`, mirroring
//! the exact request shape `rpc::send::send_transaction` already uses
//! (`{"encoding":"base64","skipPreflight":false,"maxRetries":0}`) rather
//! than reusing that crate's `pool::call_one` (which is `pub(crate)`-only
//! there, by that crate's own design — `rpc` is the one place that owns
//! an HTTP connection to a *single* endpoint; this module only reaches
//! `Endpoint::http_url()`, the one piece of that crate's public surface
//! built for exactly this kind of external reuse).
//!
//! **Gated the same way `rpc::send` gates itself**: outside
//! [`types::Mode::Live`], [`RpcRaceSender::race_send`] returns
//! `Ok(None)` before a single network call is made.

use std::str::FromStr;

use solana_sdk::signature::Signature;
use tokio::task::JoinSet;

use rpc::Pool;
use types::Mode;

use crate::error::{LandError, LanderResult};

/// Races `sendTransaction` across every endpoint in a [`Pool`].
#[derive(Debug, Clone)]
pub struct RpcRaceSender {
    http: reqwest::Client,
}

impl Default for RpcRaceSender {
    fn default() -> Self {
        Self::new()
    }
}

impl RpcRaceSender {
    pub fn new() -> Self {
        Self::with_http(reqwest::Client::new())
    }

    pub fn with_http(http: reqwest::Client) -> Self {
        Self { http }
    }

    /// Sends `signed_tx_base64` to every endpoint in `pool` at once,
    /// returning the first accepted signature. Outside [`Mode::Live`]
    /// this never touches the network at all, matching
    /// `rpc::send::send_transaction`'s own dry-run gate.
    pub async fn race_send(
        &self,
        mode: Mode,
        pool: &Pool,
        signed_tx_base64: &str,
    ) -> LanderResult<Option<String>> {
        if !mode.permits_live_send() {
            tracing::info!(mode = %mode, "lander: rpc race send is a dry run, no network call made");
            return Ok(None);
        }

        let endpoints: Vec<(String, String)> = pool
            .endpoints()
            .iter()
            .map(|e| (e.name.clone(), e.http_url().to_string()))
            .collect();
        if endpoints.is_empty() {
            return Err(LandError::Http {
                what: "rpc race send",
                detail: "no endpoints configured".to_string(),
            });
        }

        let mut set = JoinSet::new();
        for (name, url) in endpoints {
            let http = self.http.clone();
            let tx = signed_tx_base64.to_string();
            set.spawn(async move { (name, send_one(&http, &url, &tx).await) });
        }

        let mut errors = Vec::new();
        while let Some(joined) = set.join_next().await {
            let (name, result) = joined
                .map_err(|e| LandError::Encode(format!("rpc race send task panicked: {e}")))?;
            match result {
                // First acceptance wins; dropping `set` here aborts
                // every still-running race participant.
                Ok(signature) => {
                    tracing::info!(endpoint = %name, signature = %signature, "lander: rpc race send landed");
                    return Ok(Some(signature));
                }
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }

        Err(LandError::Http {
            what: "rpc race send",
            detail: format!("every endpoint failed: [{}]", errors.join("; ")),
        })
    }
}

async fn send_one(
    http: &reqwest::Client,
    url: &str,
    signed_tx_base64: &str,
) -> LanderResult<String> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "sendTransaction",
        "params": [
            signed_tx_base64,
            { "encoding": "base64", "skipPreflight": false, "maxRetries": 0 },
        ],
    });

    let response = http
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|e| LandError::Http {
            what: "rpc race send endpoint",
            detail: e.to_string(),
        })?;

    let value: serde_json::Value = response
        .json()
        .await
        .map_err(|e| LandError::ResponseParse {
            what: "rpc race send endpoint",
            detail: e.to_string(),
        })?;

    if let Some(err) = value.get("error") {
        return Err(LandError::ResponseParse {
            what: "rpc race send endpoint",
            detail: format!("rpc error: {err}"),
        });
    }

    let signature = value
        .get("result")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LandError::ResponseParse {
            what: "rpc race send endpoint",
            detail: "response had no string result".to_string(),
        })?
        .to_string();

    Signature::from_str(&signature).map_err(|e| LandError::ResponseParse {
        what: "rpc race send endpoint",
        detail: format!("sendTransaction returned an unparseable signature: {e}"),
    })?;

    Ok(signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpc::{Endpoint, RpcKind};
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn paper_mode_never_touches_the_network() {
        let pool = Pool::new(vec![Endpoint::new(
            "unreachable",
            "http://127.0.0.1:1",
            None,
            RpcKind::Local,
            0,
        )]);
        let sender = RpcRaceSender::new();
        let result = sender
            .race_send(Mode::Paper, &pool, "deadbeef")
            .await
            .unwrap();
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn races_two_endpoints_and_returns_the_one_that_accepts() {
        let slow = MockServer::start().await;
        let fast = MockServer::start().await;

        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "error": { "code": -32005, "message": "rate limited" },
                    }))
                    .set_delay(std::time::Duration::from_millis(200)),
            )
            .mount(&slow)
            .await;

        // The all-zero base58 signature — same placeholder value
        // `signer::protocol`'s own tests use (`"1".repeat(64)` decodes
        // to 64 zero bytes, a shape `Signature::from_str` accepts).
        let fake_signature = "1".repeat(64);
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": fake_signature,
            })))
            .mount(&fast)
            .await;

        let pool = Pool::new(vec![
            Endpoint::new("slow", slow.uri(), None, RpcKind::Local, 0),
            Endpoint::new("fast", fast.uri(), None, RpcKind::Local, 1),
        ]);
        let sender = RpcRaceSender::new();
        let result = sender
            .race_send(Mode::Live, &pool, "ZmFrZS1zaWduZWQtdHg=")
            .await
            .unwrap();
        assert_eq!(result, Some(fake_signature));
    }

    #[tokio::test]
    async fn every_endpoint_failing_is_a_real_error_not_a_silent_none() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": { "code": -32602, "message": "bad transaction" },
            })))
            .mount(&server)
            .await;

        let pool = Pool::new(vec![Endpoint::new(
            "only",
            server.uri(),
            None,
            RpcKind::Local,
            0,
        )]);
        let sender = RpcRaceSender::new();
        let result = sender.race_send(Mode::Live, &pool, "deadbeef").await;
        assert!(result.is_err());
    }
}
