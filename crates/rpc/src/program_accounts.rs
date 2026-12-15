//! `getProgramAccounts` (memcmp-filtered, optionally data-sliced) and
//! `getSignaturesForAddress` — the two real Solana JSON-RPC calls
//! `risk::serial_launch_gate` needs to count a pump.fun creator
//! wallet's own bonding-curve launches in a recent window.
//!
//! Ported from the owner's real TypeScript production bot's
//! `serialDevCheck()` (`~/.padre-bot/bot.mjs`, 2026-11-26 — itself a
//! fallback onto this exact pair of RPC calls after pump.fun's own
//! `frontend-api-v3.pump.fun/coins?creator=` endpoint was retired
//! 2026-12-02) onto this crate's own [`Pool::call_with_failover`], the
//! same convention `accounts.rs`/`confirm.rs`/`simulate.rs` already use
//! — no second HTTP client, no second retry/failover policy.

use async_trait::async_trait;
use base64::Engine;
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::error::{RpcError, RpcResult};
use crate::pool::Pool;

/// One account [`ProgramAccountFetcher::get_program_accounts_memcmp`]
/// returned: its own pubkey, plus whatever bytes the call's own
/// `data_slice` asked for (never a whole account unless the caller asks
/// for it) — a caller that only needs one flag byte, like
/// `serial_launch_gate`'s pump bonding-curve `complete` byte, gets
/// exactly that range back, already base64-decoded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramAccountEntry {
    pub pubkey: Pubkey,
    pub data: Vec<u8>,
}

/// One row [`ProgramAccountFetcher::get_signatures_for_address`]
/// returned — newest-first, same ordering as the real RPC method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignatureInfo {
    pub signature: String,
    pub block_time: Option<i64>,
}

/// Object-safe (no generics), same convention every other per-concern
/// trait in this crate (`Sender`/`Confirmer`/`Simulator`/
/// `AccountFetcher`) already uses, so `risk::serial_launch_gate` can
/// hold `&dyn ProgramAccountFetcher` without naming `Pool` directly.
#[async_trait]
pub trait ProgramAccountFetcher: Send + Sync {
    /// `getProgramAccounts(program_id)` filtered by one memcmp (the
    /// bytes at `offset` into each matching account's data must equal
    /// `needle`'s own 32 raw bytes), optionally sliced to
    /// `data_slice = Some((offset, length))`.
    async fn get_program_accounts_memcmp(
        &self,
        program_id: &Pubkey,
        offset: usize,
        needle: &Pubkey,
        data_slice: Option<(usize, usize)>,
    ) -> RpcResult<Vec<ProgramAccountEntry>>;

    /// `getSignaturesForAddress(address, {limit})`.
    async fn get_signatures_for_address(
        &self,
        address: &Pubkey,
        limit: usize,
    ) -> RpcResult<Vec<SignatureInfo>>;
}

pub(crate) async fn get_program_accounts_memcmp(
    pool: &Pool,
    program_id: &Pubkey,
    offset: usize,
    needle: &Pubkey,
    data_slice: Option<(usize, usize)>,
) -> RpcResult<Vec<ProgramAccountEntry>> {
    let filters =
        serde_json::json!([{ "memcmp": { "offset": offset, "bytes": needle.to_string() } }]);
    get_program_accounts_filtered(pool, program_id, filters, data_slice).await
}

/// One memcmp filter on arbitrary bytes (e.g. an 8-byte Anchor account
/// discriminator), base64-encoded so no base58 dependency is needed.
pub fn memcmp_bytes_filter(offset: usize, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({ "memcmp": {
        "offset": offset,
        "bytes": base64::engine::general_purpose::STANDARD.encode(bytes),
        "encoding": "base64",
    } })
}

/// `getProgramAccounts(program_id)` with any JSON `filters` array
/// (`memcmp`, `dataSize`), optionally data-sliced.
pub async fn get_program_accounts_filtered(
    pool: &Pool,
    program_id: &Pubkey,
    filters: serde_json::Value,
    data_slice: Option<(usize, usize)>,
) -> RpcResult<Vec<ProgramAccountEntry>> {
    let mut config = serde_json::json!({ "encoding": "base64", "filters": filters });
    if let Some((slice_offset, slice_len)) = data_slice {
        config["dataSlice"] = serde_json::json!({ "offset": slice_offset, "length": slice_len });
    }
    let params = serde_json::json!([program_id.to_string(), config]);
    let (endpoint, result) = pool
        .call_with_failover("getProgramAccounts", params)
        .await?;
    let rows = result.as_array().ok_or_else(|| RpcError::InvalidResponse {
        endpoint: endpoint.clone(),
        detail: "getProgramAccounts did not return an array".to_string(),
    })?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let pubkey_str = row.get("pubkey").and_then(|v| v.as_str()).ok_or_else(|| {
            RpcError::InvalidResponse {
                endpoint: endpoint.clone(),
                detail: "getProgramAccounts row missing pubkey".to_string(),
            }
        })?;
        let pubkey: Pubkey = pubkey_str.parse().map_err(|_| RpcError::InvalidResponse {
            endpoint: endpoint.clone(),
            detail: format!("getProgramAccounts row had an unparseable pubkey {pubkey_str}"),
        })?;
        let data_b64 = row
            .get("account")
            .and_then(|a| a.get("data"))
            .and_then(|d| d.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let data = base64::engine::general_purpose::STANDARD
            .decode(data_b64)
            .map_err(|_| RpcError::InvalidResponse {
                endpoint: endpoint.clone(),
                detail: "getProgramAccounts row had invalid base64 data".to_string(),
            })?;
        out.push(ProgramAccountEntry { pubkey, data });
    }
    Ok(out)
}

pub(crate) async fn get_signatures_for_address(
    pool: &Pool,
    address: &Pubkey,
    limit: usize,
) -> RpcResult<Vec<SignatureInfo>> {
    let params = serde_json::json!([address.to_string(), { "limit": limit }]);
    let (endpoint, result) = pool
        .call_with_failover("getSignaturesForAddress", params)
        .await?;
    let rows = result.as_array().ok_or_else(|| RpcError::InvalidResponse {
        endpoint,
        detail: "getSignaturesForAddress did not return an array".to_string(),
    })?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let signature = row.get("signature")?.as_str()?.to_string();
            let block_time = row.get("blockTime").and_then(serde_json::Value::as_i64);
            Some(SignatureInfo {
                signature,
                block_time,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_info_parses_from_a_real_shaped_row() {
        let row = serde_json::json!({"signature": "abc", "slot": 1, "err": null, "memo": null, "blockTime": 1_765_000_000});
        let sig = row.get("signature").unwrap().as_str().unwrap().to_string();
        let block_time = row.get("blockTime").and_then(serde_json::Value::as_i64);
        assert_eq!(
            SignatureInfo {
                signature: sig,
                block_time
            },
            SignatureInfo {
                signature: "abc".to_string(),
                block_time: Some(1_765_000_000)
            }
        );
    }
}
