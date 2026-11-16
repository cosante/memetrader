//! Account and multiple-account fetches.
//!
//! Returns raw base64 account data; decoding that into a typed account
//! layout (SPL token account, pump.fun bonding curve, ...) is the
//! `decode` crate's (FP-11) job, not this one's.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::error::RpcResult;
use crate::pool::Pool;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountData {
    pub lamports: u64,
    pub owner: String,
    pub data_base64: String,
    pub executable: bool,
    pub rent_epoch: u64,
}

#[async_trait]
pub trait AccountFetcher: Send + Sync {
    async fn get_account(&self, pubkey: &Pubkey) -> RpcResult<Option<AccountData>>;
    async fn get_multiple_accounts(
        &self,
        pubkeys: &[Pubkey],
    ) -> RpcResult<Vec<Option<AccountData>>>;
}

fn parse_account_value(value: &serde_json::Value) -> Option<AccountData> {
    if value.is_null() {
        return None;
    }
    let data_base64 = value
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    Some(AccountData {
        lamports: value
            .get("lamports")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        owner: value
            .get("owner")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        data_base64,
        executable: value
            .get("executable")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        rent_epoch: value
            .get("rentEpoch")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
    })
}

pub(crate) async fn get_account(pool: &Pool, pubkey: &Pubkey) -> RpcResult<Option<AccountData>> {
    let params = serde_json::json!([pubkey.to_string(), { "encoding": "base64" }]);
    let (_, result) = pool.call_with_failover("getAccountInfo", params).await?;
    Ok(parse_account_value(
        result.get("value").unwrap_or(&serde_json::Value::Null),
    ))
}

pub(crate) async fn get_multiple_accounts(
    pool: &Pool,
    pubkeys: &[Pubkey],
) -> RpcResult<Vec<Option<AccountData>>> {
    let keys: Vec<String> = pubkeys.iter().map(|p| p.to_string()).collect();
    let params = serde_json::json!([keys, { "encoding": "base64" }]);
    let (endpoint, result) = pool
        .call_with_failover("getMultipleAccounts", params)
        .await?;
    let values = result
        .get("value")
        .and_then(|v| v.as_array())
        .ok_or_else(|| crate::error::RpcError::InvalidResponse {
            endpoint,
            detail: "getMultipleAccounts did not return a `value` array".to_string(),
        })?;
    Ok(values.iter().map(parse_account_value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_existing_account() {
        let fixture = serde_json::json!({
            "lamports": 2_039_280,
            "owner": "11111111111111111111111111111111",
            "data": ["aGVsbG8=", "base64"],
            "executable": false,
            "rentEpoch": 361,
        });
        let account = parse_account_value(&fixture).unwrap();
        assert_eq!(account.lamports, 2_039_280);
        assert_eq!(account.data_base64, "aGVsbG8=");
        assert!(!account.executable);
    }

    #[test]
    fn missing_account_parses_to_none() {
        assert!(parse_account_value(&serde_json::Value::Null).is_none());
    }
}
