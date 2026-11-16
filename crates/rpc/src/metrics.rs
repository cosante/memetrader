//! Per-endpoint counters for the `report` crate (FP-37), still unbuilt
//! as of this task — this module is the stable shape that crate will
//! eventually read. Distinct from `health.rs`: health is "is this
//! endpoint usable *right now*" (resets on one success), metrics are
//! lifetime cumulative totals that never reset, so a dashboard can show
//! "endpoint X has a 2% lifetime failure rate" even on a day it is
//! perfectly healthy.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Cumulative counters for one endpoint, across every RPC method called
/// through it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct EndpointMetricsSnapshot {
    pub requests_total: u64,
    pub successes_total: u64,
    pub failures_total: u64,
    pub total_rtt_ms: u64,
}

impl EndpointMetricsSnapshot {
    /// Average round-trip time across every successful call, or `None`
    /// if this endpoint has never succeeded.
    pub fn average_rtt_ms(&self) -> Option<f64> {
        if self.successes_total == 0 {
            None
        } else {
            Some(self.total_rtt_ms as f64 / self.successes_total as f64)
        }
    }

    pub fn failure_rate(&self) -> Option<f64> {
        if self.requests_total == 0 {
            None
        } else {
            Some(self.failures_total as f64 / self.requests_total as f64)
        }
    }
}

#[derive(Debug, Default)]
struct Counters {
    requests_total: u64,
    successes_total: u64,
    failures_total: u64,
    total_rtt_ms: u64,
}

/// Thread-safe per-endpoint lifetime counters. `pool::Pool::call_one`
/// records into this on every single request, success or failure.
#[derive(Debug, Default)]
pub struct Metrics {
    by_endpoint: Mutex<HashMap<String, Counters>>,
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_success(&self, name: &str, rtt_ms: u64) {
        let mut map = self.by_endpoint.lock().expect("metrics mutex poisoned");
        let counters = map.entry(name.to_string()).or_default();
        counters.requests_total += 1;
        counters.successes_total += 1;
        counters.total_rtt_ms += rtt_ms;
    }

    pub fn record_failure(&self, name: &str) {
        let mut map = self.by_endpoint.lock().expect("metrics mutex poisoned");
        let counters = map.entry(name.to_string()).or_default();
        counters.requests_total += 1;
        counters.failures_total += 1;
    }

    pub fn snapshot(&self) -> HashMap<String, EndpointMetricsSnapshot> {
        let map = self.by_endpoint.lock().expect("metrics mutex poisoned");
        map.iter()
            .map(|(name, c)| {
                (
                    name.clone(),
                    EndpointMetricsSnapshot {
                        requests_total: c.requests_total,
                        successes_total: c.successes_total,
                        failures_total: c.failures_total,
                        total_rtt_ms: c.total_rtt_ms,
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_across_calls_and_never_resets() {
        let metrics = Metrics::new();
        metrics.record_success("primary", 10);
        metrics.record_success("primary", 30);
        metrics.record_failure("primary");

        let snapshot = metrics.snapshot();
        let primary = snapshot.get("primary").unwrap();
        assert_eq!(primary.requests_total, 3);
        assert_eq!(primary.successes_total, 2);
        assert_eq!(primary.failures_total, 1);
        assert_eq!(primary.average_rtt_ms(), Some(20.0));
        assert!((primary.failure_rate().unwrap() - (1.0 / 3.0)).abs() < 1e-9);
    }

    #[test]
    fn unknown_endpoint_has_no_snapshot_entry() {
        let metrics = Metrics::new();
        assert!(!metrics.snapshot().contains_key("never-called"));
    }
}
