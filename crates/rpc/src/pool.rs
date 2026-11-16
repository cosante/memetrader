//! Ordered/raced endpoints for send and read.
//!
//! [`Pool`] is the one place that actually opens an HTTP connection to an
//! RPC endpoint. Every other module in this crate (`send`, `confirm`,
//! `simulate`, `accounts`, `blockhash`) builds a JSON-RPC method name and
//! params, hands them to [`Pool::call_with_failover`], and parses the
//! typed result back out — none of them touch `reqwest` directly.

use std::fmt;
use std::str::FromStr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{RpcError, RpcResult};
use crate::health::HealthTracker;
use crate::metrics::Metrics;

/// Coarse classification of an endpoint, used only to pick sane
/// defaults (timeout, retry budget) — never to decide trust (that is
/// `policy::VenueAllowlist`'s job, for venues, not RPC transport).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcKind {
    /// Local or owner-run validator/RPC — what this crate's own test
    /// suite always talks to.
    Local,
    /// A free, shared public endpoint (rate-limited, no SLA).
    PublicShared,
    /// A paid/dedicated endpoint.
    Dedicated,
}

impl fmt::Display for RpcKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            RpcKind::Local => "local",
            RpcKind::PublicShared => "public_shared",
            RpcKind::Dedicated => "dedicated",
        };
        f.write_str(s)
    }
}

impl FromStr for RpcKind {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('-', "_").as_str() {
            "local" => Ok(RpcKind::Local),
            "public_shared" | "public" | "shared" => Ok(RpcKind::PublicShared),
            "dedicated" => Ok(RpcKind::Dedicated),
            _ => Err(()),
        }
    }
}

/// One configured RPC endpoint, inside the pool. `http_url`/`ws_url` are
/// private and this type's [`fmt::Debug`] never prints them — an
/// endpoint URL may carry an API key as a query parameter.
#[derive(Clone)]
pub struct Endpoint {
    pub name: String,
    http_url: String,
    ws_url: Option<String>,
    pub kind: RpcKind,
    pub priority: u32,
}

impl Endpoint {
    pub fn new(
        name: impl Into<String>,
        http_url: impl Into<String>,
        ws_url: Option<String>,
        kind: RpcKind,
        priority: u32,
    ) -> Self {
        Self {
            name: name.into(),
            http_url: http_url.into(),
            ws_url,
            kind,
            priority,
        }
    }

    pub fn from_config(config: crate::config::EndpointConfig) -> Self {
        Self::new(
            config.name,
            config.http_url,
            config.ws_url,
            config.kind,
            config.priority,
        )
    }

    pub fn http_url(&self) -> &str {
        &self.http_url
    }

    pub fn ws_url(&self) -> Option<&str> {
        self.ws_url.as_deref()
    }
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("priority", &self.priority)
            .field("http_url", &"[redacted]")
            .field("has_ws", &self.ws_url.is_some())
            .finish()
    }
}

/// How long one single HTTP RPC call may take before this crate gives
/// up on that endpoint for this attempt and moves to the next.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The multi-endpoint HTTP client pool. Owns the `reqwest::Client`,
/// the ordered endpoint list, and the shared health/metrics tables.
pub struct Pool {
    client: reqwest::Client,
    endpoints: Vec<Endpoint>,
    pub(crate) health: HealthTracker,
    pub(crate) metrics: Metrics,
}

impl Pool {
    /// Build a pool from an explicit endpoint list, ordered by
    /// `priority` ascending (ties broken by original order).
    pub fn new(mut endpoints: Vec<Endpoint>) -> Self {
        endpoints.sort_by_key(|e| e.priority);
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            endpoints,
            health: HealthTracker::new(),
            metrics: Metrics::new(),
        }
    }

    /// Convenience constructor reading `RPC_URL_*` env vars.
    pub fn from_env() -> Self {
        Self::new(
            crate::config::endpoints_from_env()
                .into_iter()
                .map(Endpoint::from_config)
                .collect(),
        )
    }

    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    pub fn find(&self, name: &str) -> Option<&Endpoint> {
        self.endpoints.iter().find(|e| e.name == name)
    }

    /// Endpoints in the order a failover attempt should try them:
    /// healthy ones first (by priority), then unhealthy ones (by
    /// priority) as a last resort — a flaky endpoint is still worth
    /// trying once everything else has failed.
    fn attempt_order(&self) -> Vec<&Endpoint> {
        let (mut healthy, mut unhealthy): (Vec<&Endpoint>, Vec<&Endpoint>) = self
            .endpoints
            .iter()
            .partition(|e| self.health.is_healthy(&e.name));
        healthy.sort_by_key(|e| e.priority);
        unhealthy.sort_by_key(|e| e.priority);
        healthy.append(&mut unhealthy);
        healthy
    }

    /// One JSON-RPC 2.0 call against a single endpoint, no failover.
    /// Records health and metrics for `endpoint` either way.
    pub(crate) async fn call_one(
        &self,
        endpoint: &Endpoint,
        method: &str,
        params: Value,
    ) -> RpcResult<Value> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });

        let started = Instant::now();
        let response = self
            .client
            .post(endpoint.http_url())
            .json(&body)
            .send()
            .await;

        let response = match response {
            Ok(r) => r,
            Err(e) => {
                self.health.record_failure(&endpoint.name);
                self.metrics.record_failure(&endpoint.name);
                let error = if e.is_timeout() {
                    RpcError::Timeout {
                        endpoint: endpoint.name.clone(),
                    }
                } else {
                    RpcError::Http {
                        endpoint: endpoint.name.clone(),
                        detail: e.to_string(),
                    }
                };
                return Err(error);
            }
        };

        let parsed: Result<Value, _> = response.json().await;
        let parsed = match parsed {
            Ok(v) => v,
            Err(e) => {
                self.health.record_failure(&endpoint.name);
                self.metrics.record_failure(&endpoint.name);
                return Err(RpcError::InvalidJson {
                    endpoint: endpoint.name.clone(),
                    detail: e.to_string(),
                });
            }
        };

        if let Some(error) = parsed.get("error") {
            self.health.record_failure(&endpoint.name);
            self.metrics.record_failure(&endpoint.name);
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
                .to_string();
            return Err(RpcError::RpcReturnedError {
                endpoint: endpoint.name.clone(),
                code,
                message,
            });
        }

        let result = parsed
            .get("result")
            .cloned()
            .ok_or_else(|| RpcError::InvalidResponse {
                endpoint: endpoint.name.clone(),
                detail: "response had neither `result` nor `error`".to_string(),
            })?;

        let rtt = started.elapsed();
        self.health.record_success(&endpoint.name, rtt);
        self.metrics
            .record_success(&endpoint.name, rtt.as_millis() as u64);
        tracing::debug!(endpoint = %endpoint.name, method, rtt_ms = rtt.as_millis() as u64, "rpc: call succeeded");
        Ok(result)
    }

    /// Try every endpoint in [`Self::attempt_order`], returning the
    /// first success as `(endpoint_name, result)`. Each endpoint gets
    /// [`RETRIES_PER_ENDPOINT`] attempts before this moves on, so a
    /// single transient blip on the primary endpoint does not fail over
    /// to a possibly-worse secondary unnecessarily.
    pub(crate) async fn call_with_failover(
        &self,
        method: &str,
        params: Value,
    ) -> RpcResult<(String, Value)> {
        const RETRIES_PER_ENDPOINT: u32 = 2;

        let order = self.attempt_order();
        if order.is_empty() {
            return Err(RpcError::NoEndpoints);
        }

        let mut attempts = Vec::new();
        for endpoint in order {
            let mut last_err = None;
            for _ in 0..RETRIES_PER_ENDPOINT {
                match self.call_one(endpoint, method, params.clone()).await {
                    Ok(result) => return Ok((endpoint.name.clone(), result)),
                    Err(e) => last_err = Some(e),
                }
            }
            if let Some(e) = last_err {
                tracing::warn!(endpoint = %endpoint.name, method, error = %e, "rpc: endpoint failed, trying next");
                attempts.push(format!("{}: {e}", endpoint.name));
            }
        }

        Err(RpcError::AllEndpointsFailed { attempts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(name: &str, url: &str, priority: u32) -> Endpoint {
        Endpoint::new(name, url, None, RpcKind::Local, priority)
    }

    #[test]
    fn attempt_order_prefers_lower_priority_first() {
        let pool = Pool::new(vec![
            endpoint("secondary", "http://127.0.0.1:1", 1),
            endpoint("primary", "http://127.0.0.1:2", 0),
        ]);
        let order: Vec<&str> = pool
            .attempt_order()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(order, vec!["primary", "secondary"]);
    }

    #[test]
    fn attempt_order_moves_unhealthy_endpoints_to_the_end() {
        let pool = Pool::new(vec![
            endpoint("primary", "http://127.0.0.1:1", 0),
            endpoint("secondary", "http://127.0.0.1:2", 1),
        ]);
        for _ in 0..HealthTracker::UNHEALTHY_AFTER_CONSECUTIVE_FAILURES {
            pool.health.record_failure("primary");
        }
        let order: Vec<&str> = pool
            .attempt_order()
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(order, vec!["secondary", "primary"]);
    }

    #[test]
    fn debug_never_prints_the_url() {
        let e = endpoint("primary", "http://127.0.0.1:1/?api-key=super-secret", 0);
        let rendered = format!("{e:?}");
        assert!(!rendered.contains("super-secret"));
    }
}
