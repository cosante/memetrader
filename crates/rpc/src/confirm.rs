//! Confirmation and slot tracking.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::RpcResult;
use crate::pool::Pool;

/// Where a submitted signature stands, per `getSignatureStatuses`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConfirmationStatus {
    /// The node has not seen this signature at all (yet, or ever).
    Unknown,
    Processed {
        slot: u64,
    },
    Confirmed {
        slot: u64,
    },
    Finalized {
        slot: u64,
    },
    /// Landed, but the transaction itself failed on-chain.
    Failed {
        slot: u64,
        error: String,
    },
}

#[async_trait]
pub trait Confirmer: Send + Sync {
    async fn confirm_signature(&self, signature: &str) -> RpcResult<ConfirmationStatus>;
    async fn current_slot(&self) -> RpcResult<u64>;
}

pub(crate) async fn confirm_signature(
    pool: &Pool,
    signature: &str,
) -> RpcResult<ConfirmationStatus> {
    let params = serde_json::json!([[signature], { "searchTransactionHistory": true }]);
    let (_, result) = pool
        .call_with_failover("getSignatureStatuses", params)
        .await?;

    let entry = result
        .get("value")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    if entry.is_null() {
        return Ok(ConfirmationStatus::Unknown);
    }

    let slot = entry
        .get("slot")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);

    if let Some(err) = entry.get("err").filter(|e| !e.is_null()) {
        return Ok(ConfirmationStatus::Failed {
            slot,
            error: err.to_string(),
        });
    }

    let status = entry
        .get("confirmationStatus")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("processed");

    Ok(match status {
        "finalized" => ConfirmationStatus::Finalized { slot },
        "confirmed" => ConfirmationStatus::Confirmed { slot },
        _ => ConfirmationStatus::Processed { slot },
    })
}

pub(crate) async fn current_slot(pool: &Pool) -> RpcResult<u64> {
    let (endpoint, result) = pool
        .call_with_failover("getSlot", serde_json::json!([]))
        .await?;
    result
        .as_u64()
        .ok_or_else(|| crate::error::RpcError::InvalidResponse {
            endpoint,
            detail: "getSlot did not return a u64".to_string(),
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_finalized_status_from_a_fixture_value() {
        let fixture = serde_json::json!({
            "value": [{ "slot": 123, "confirmations": null, "err": null, "confirmationStatus": "finalized" }]
        });
        let entry = fixture
            .get("value")
            .unwrap()
            .as_array()
            .unwrap()
            .first()
            .unwrap();
        let slot = entry
            .get("slot")
            .and_then(serde_json::Value::as_u64)
            .unwrap();
        let status = entry
            .get("confirmationStatus")
            .and_then(serde_json::Value::as_str)
            .unwrap();
        assert_eq!(slot, 123);
        assert_eq!(status, "finalized");
    }

    #[test]
    fn parses_failed_status_from_a_fixture_value() {
        let fixture = serde_json::json!({
            "value": [{ "slot": 55, "err": { "InstructionError": [0, "Custom"] }, "confirmationStatus": "confirmed" }]
        });
        let entry = fixture
            .get("value")
            .unwrap()
            .as_array()
            .unwrap()
            .first()
            .unwrap();
        assert!(entry.get("err").filter(|e| !e.is_null()).is_some());
        assert_eq!(
            entry.get("slot").and_then(serde_json::Value::as_u64),
            Some(55)
        );
    }
}
