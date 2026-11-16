//! Transaction send with retries and idempotent signatures.
//!
//! This module never signs anything — it takes an already-signed,
//! base64-encoded transaction (the `signer` crate's output) and either
//! forwards it to `sendTransaction`, or, outside [`types::Mode::Live`],
//! never touches the network at all and reports a [`SendResult::DryRun`]
//! instead. [`types::Mode::permits_live_send`] is the one gate checked
//! here — the same centralized check `signer`/`policy` already use, so
//! there is exactly one place in the whole workspace that decides
//! "does this leave the process for real".
//!
//! Retries/failover for the one `sendTransaction` call itself are
//! `pool::Pool::call_with_failover`'s job (shared with every other RPC
//! method in this crate); "idempotent" here means repeating a send with
//! the same signed bytes is safe — Solana itself dedupes by transaction
//! signature, so resubmitting the identical bytes after a dropped
//! response is never a double-send.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use solana_sdk::signature::Signature;
use std::str::FromStr;

use crate::error::RpcResult;
use crate::pool::Pool;

/// Outcome of one [`Sender::send_transaction`] call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SendResult {
    /// `mode` was not [`types::Mode::Live`]: nothing was sent, no
    /// network call was made at all.
    DryRun { reason: String },
    /// The endpoint accepted the transaction and returned a signature.
    /// Acceptance is not confirmation — see `confirm.rs`.
    Sent { endpoint: String, signature: String },
}

/// Sends an already-signed transaction, subject to [`types::Mode`].
#[async_trait]
pub trait Sender: Send + Sync {
    async fn send_transaction(
        &self,
        mode: types::Mode,
        signed_tx_base64: &str,
    ) -> RpcResult<SendResult>;
}

pub(crate) async fn send_transaction(
    pool: &Pool,
    mode: types::Mode,
    signed_tx_base64: &str,
) -> RpcResult<SendResult> {
    if !mode.permits_live_send() {
        tracing::info!(mode = %mode, "rpc: send_transaction is a dry run, no network call made");
        return Ok(SendResult::DryRun {
            reason: format!("mode is {mode}, not live"),
        });
    }

    let params = serde_json::json!([
        signed_tx_base64,
        { "encoding": "base64", "skipPreflight": false, "maxRetries": 0 },
    ]);
    let (endpoint, result) = pool.call_with_failover("sendTransaction", params).await?;
    let signature = result.as_str().unwrap_or_default().to_string();
    // Validate it actually parses as a real signature shape before
    // handing it back — a malformed value here should surface as an
    // error, not a `Sent` result an agent might trust.
    let _ =
        Signature::from_str(&signature).map_err(|e| crate::error::RpcError::InvalidResponse {
            endpoint: endpoint.clone(),
            detail: format!("sendTransaction returned an unparseable signature: {e}"),
        })?;

    tracing::info!(endpoint = %endpoint, signature = %signature, "rpc: transaction sent live");
    Ok(SendResult::Sent {
        endpoint,
        signature,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::{Endpoint, RpcKind};

    #[tokio::test]
    async fn paper_mode_never_touches_the_network() {
        // An endpoint pointed at a port nothing listens on: if this test
        // passes, we know the dry-run path really did return before any
        // connection attempt (a real attempt would error, not succeed).
        let pool = Pool::new(vec![Endpoint::new(
            "unreachable",
            "http://127.0.0.1:1",
            None,
            RpcKind::Local,
            0,
        )]);

        let result = send_transaction(&pool, types::Mode::Paper, "deadbeef")
            .await
            .unwrap();
        assert!(matches!(result, SendResult::DryRun { .. }));
    }

    #[tokio::test]
    async fn replay_mode_never_touches_the_network() {
        let pool = Pool::new(vec![Endpoint::new(
            "unreachable",
            "http://127.0.0.1:1",
            None,
            RpcKind::Local,
            0,
        )]);

        let result = send_transaction(&pool, types::Mode::Replay, "deadbeef")
            .await
            .unwrap();
        assert!(matches!(result, SendResult::DryRun { .. }));
    }
}
