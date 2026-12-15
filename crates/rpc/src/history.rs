//! Transaction history for indexers: paged `getSignaturesForAddress`
//! (with `before` / `until`) and `getTransaction` as raw JSON, both on
//! [`Pool::call_with_failover`], the same failover every other call here uses.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use solana_sdk::pubkey::Pubkey;

use crate::error::{RpcError, RpcResult};
use crate::pool::Pool;

/// One signature row, newest first, with the fields an indexer needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRow {
    pub signature: String,
    pub slot: u64,
    pub block_time: Option<i64>,
    /// The transaction failed on chain (its effects never happened).
    pub failed: bool,
}

/// One page of `getSignaturesForAddress(address, {limit, before, until})`.
/// `limit` is capped at the RPC maximum of 1000.
pub async fn signatures_page(
    pool: &Pool,
    address: &Pubkey,
    limit: usize,
    before: Option<&str>,
    until: Option<&str>,
) -> RpcResult<Vec<SignatureRow>> {
    let mut opts = serde_json::json!({ "limit": limit.min(1000), "commitment": "confirmed" });
    if let Some(b) = before {
        opts["before"] = Value::String(b.to_string());
    }
    if let Some(u) = until {
        opts["until"] = Value::String(u.to_string());
    }
    let (endpoint, result) = pool
        .call_with_failover(
            "getSignaturesForAddress",
            serde_json::json!([address.to_string(), opts]),
        )
        .await?;
    let rows = result.as_array().ok_or_else(|| RpcError::InvalidResponse {
        endpoint,
        detail: "getSignaturesForAddress did not return an array".to_string(),
    })?;
    Ok(rows.iter().filter_map(parse_signature_row).collect())
}

fn parse_signature_row(row: &Value) -> Option<SignatureRow> {
    Some(SignatureRow {
        signature: row.get("signature")?.as_str()?.to_string(),
        slot: row.get("slot")?.as_u64()?,
        block_time: row.get("blockTime").and_then(Value::as_i64),
        failed: row.get("err").is_some_and(|e| !e.is_null()),
    })
}

/// `getTransaction(signature, json, v0)` as the RPC returns it, or `None`
/// when the node no longer (or not yet) has it.
pub async fn transaction_json(pool: &Pool, signature: &str) -> RpcResult<Option<Value>> {
    let params = serde_json::json!([
        signature,
        { "encoding": "json", "maxSupportedTransactionVersion": 0, "commitment": "confirmed" }
    ]);
    let (_, result) = pool.call_with_failover("getTransaction", params).await?;
    Ok((!result.is_null()).then_some(result))
}

/// Highest transaction version this client reads. Mainnet carries v1
/// transactions (same JSON shape as v0 plus `transactionConfig`); a
/// request capped at 0 fails on them with -32015.
pub const MAX_TX_VERSION: u8 = 1;

/// `getTransaction` like [`transaction_json`] but accepting every
/// version up to [`MAX_TX_VERSION`].
pub async fn transaction_json_any_version(pool: &Pool, signature: &str) -> RpcResult<Option<Value>> {
    let params = serde_json::json!([
        signature,
        { "encoding": "json", "maxSupportedTransactionVersion": MAX_TX_VERSION, "commitment": "confirmed" }
    ]);
    let (_, result) = pool.call_with_failover("getTransaction", params).await?;
    Ok((!result.is_null()).then_some(result))
}

/// `getTokenLargestAccounts(mint)`: up to 20 (token account, raw amount)
/// rows, largest first. Works on RPCs that refuse getProgramAccounts on
/// the token programs (public devnet / mainnet-beta).
pub async fn token_largest_accounts(pool: &Pool, mint: &Pubkey) -> RpcResult<Vec<(Pubkey, u64)>> {
    let params = serde_json::json!([mint.to_string(), { "commitment": "confirmed" }]);
    let (endpoint, result) = pool.call_with_failover("getTokenLargestAccounts", params).await?;
    let rows = result
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| RpcError::InvalidResponse {
            endpoint,
            detail: "getTokenLargestAccounts had no value array".to_string(),
        })?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let address = r.get("address")?.as_str()?.parse().ok()?;
            let amount = r.get("amount")?.as_str()?.parse().ok()?;
            Some((address, amount))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_row_reads_failed_and_ok_rows() {
        let ok = serde_json::json!({"signature":"a","slot":5,"blockTime":7,"err":null});
        let bad = serde_json::json!({"signature":"b","slot":6,"blockTime":null,"err":{"InstructionError":[0,"Custom"]}});
        assert_eq!(
            parse_signature_row(&ok).unwrap(),
            SignatureRow { signature: "a".into(), slot: 5, block_time: Some(7), failed: false }
        );
        assert!(parse_signature_row(&bad).unwrap().failed);
    }
}
