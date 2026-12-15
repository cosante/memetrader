//! Pacing and rate-limit backoff for public RPC endpoints.

use std::time::Duration;

/// Public RPCs rate-limit per method (devnet: HTTP 429). Paces each call
/// and backs off 1, 2, 4, 8, 16 s on a rate limit before giving up.
pub async fn with_backoff<T, F, Fut>(mut call: F) -> crate::RpcResult<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = crate::RpcResult<T>>,
{
    const PACE: Duration = Duration::from_millis(120);
    let mut wait = Duration::from_secs(1);
    for attempt in 0.. {
        tokio::time::sleep(PACE).await;
        match call().await {
            Err(e) if attempt < 5 && is_rate_limited(&e) => {
                tracing::debug!(wait_s = wait.as_secs(), "rate limited, backing off");
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            other => return other,
        }
    }
    unreachable!("loop returns")
}

pub fn is_rate_limited(e: &crate::RpcError) -> bool {
    let s = e.to_string();
    s.contains("429") || s.to_ascii_lowercase().contains("too many requests")
}
