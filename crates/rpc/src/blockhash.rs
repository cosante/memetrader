//! Recent blockhash cache.
//!
//! Every transaction needs a recent blockhash; fetching one fresh for
//! every single build would hammer the RPC pool for no benefit (a
//! blockhash stays valid for ~60-150 Solana slots, well over a minute).
//! This cache refreshes only when the cached value is older than
//! [`BlockhashCache::TTL`].

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::RpcResult;
use crate::pool::Pool;

#[derive(Clone)]
struct Cached {
    blockhash: String,
    fetched_at: Instant,
}

pub struct BlockhashCache {
    cached: Mutex<Option<Cached>>,
}

impl Default for BlockhashCache {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockhashCache {
    /// How long a cached blockhash is trusted before this cache fetches
    /// a fresh one. Comfortably under the ~60-150 slot (~30-90s at
    /// mainnet's ~400-500ms slot time) validity window Solana itself
    /// enforces, so a cached value is never handed out so stale the
    /// network would reject it.
    pub const TTL: Duration = Duration::from_secs(5);

    pub fn new() -> Self {
        Self {
            cached: Mutex::new(None),
        }
    }

    /// Return the cached blockhash if still fresh, else fetch and cache
    /// a new one via `getLatestBlockhash`.
    pub async fn get_or_refresh(&self, pool: &Pool) -> RpcResult<String> {
        if let Some(fresh) = self.fresh_cached_value() {
            return Ok(fresh);
        }

        let (endpoint, result) = pool
            .call_with_failover(
                "getLatestBlockhash",
                serde_json::json!([{ "commitment": "confirmed" }]),
            )
            .await?;
        let blockhash = result
            .get("value")
            .and_then(|v| v.get("blockhash"))
            .and_then(|b| b.as_str())
            .ok_or_else(|| crate::error::RpcError::InvalidResponse {
                endpoint,
                detail: "getLatestBlockhash did not return value.blockhash".to_string(),
            })?
            .to_string();

        let mut guard = self.cached.lock().expect("blockhash mutex poisoned");
        *guard = Some(Cached {
            blockhash: blockhash.clone(),
            fetched_at: Instant::now(),
        });
        Ok(blockhash)
    }

    fn fresh_cached_value(&self) -> Option<String> {
        let guard = self.cached.lock().expect("blockhash mutex poisoned");
        guard.as_ref().and_then(|c| {
            if c.fetched_at.elapsed() < Self::TTL {
                Some(c.blockhash.clone())
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_cache_has_no_fresh_value() {
        let cache = BlockhashCache::new();
        assert!(cache.fresh_cached_value().is_none());
    }
}
