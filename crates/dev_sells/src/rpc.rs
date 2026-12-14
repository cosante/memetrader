//! A read-only Solana JSON-RPC client for exactly two methods:
//! `getSignaturesForAddress` and `getTransaction`. No method that
//! sends, simulates or signs exists here.

use std::time::Duration;

use serde_json::{json, Value};

use crate::{DecodedTx, DevSellsError, DevSellsResult};

pub const RPC_URL_ENV: &str = "MEMETRADER_RPC_URL";

pub struct ReadOnlyRpc {
    client: reqwest::Client,
    url: String,
}

impl ReadOnlyRpc {
    pub fn new(url: impl Into<String>) -> DevSellsResult<Self> {
        let url = url.into();
        if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") {
            return Err(DevSellsError::Rpc(
                "RPC URL must be https:// (or http://127.0.0.1 for a local node)".into(),
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| DevSellsError::Rpc(e.to_string()))?;
        Ok(Self { client, url })
    }

    async fn call(&self, method: &'static str, params: Value) -> DevSellsResult<Value> {
        debug_assert!(matches!(
            method,
            "getSignaturesForAddress" | "getTransaction"
        ));
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut delay = Duration::from_millis(500);
        for attempt in 0..4 {
            let resp = self
                .client
                .post(&self.url)
                .json(&body)
                .send()
                .await
                .map_err(|e| DevSellsError::Rpc(format!("{method}: {e}")))?;
            if resp.status().as_u16() == 429 && attempt < 3 {
                tokio::time::sleep(delay).await;
                delay *= 2;
                continue;
            }
            let v: Value = resp
                .json()
                .await
                .map_err(|e| DevSellsError::Rpc(format!("{method}: {e}")))?;
            if let Some(err) = v.get("error") {
                return Err(DevSellsError::Rpc(format!("{method}: {err}")));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(DevSellsError::Rpc(format!("{method}: rate limited")))
    }

    /// Newest-first signatures touching `address`, up to `limit`
    /// (paged 1000 at a time).
    pub async fn signatures(&self, address: &str, limit: usize) -> DevSellsResult<Vec<String>> {
        let mut out = Vec::new();
        let mut before: Option<String> = None;
        while out.len() < limit {
            let page = (limit - out.len()).min(1000);
            let mut cfg = json!({"limit": page, "commitment": "finalized"});
            if let Some(b) = &before {
                cfg["before"] = json!(b);
            }
            let res = self
                .call("getSignaturesForAddress", json!([address, cfg]))
                .await?;
            let items = res.as_array().cloned().unwrap_or_default();
            if items.is_empty() {
                break;
            }
            for it in &items {
                if let Some(sig) = it.get("signature").and_then(Value::as_str) {
                    out.push(sig.to_string());
                }
            }
            before = out.last().cloned();
            if items.len() < page {
                break;
            }
        }
        Ok(out)
    }

    pub async fn transaction(&self, signature: &str) -> DevSellsResult<DecodedTx> {
        let res = self
            .call(
                "getTransaction",
                json!([signature, {
                    "encoding": "json",
                    "maxSupportedTransactionVersion": 0,
                    "commitment": "finalized"
                }]),
            )
            .await?;
        DecodedTx::from_json(&res)
    }
}
