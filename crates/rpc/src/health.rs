//! Endpoint health, error rate, and rtt.
//!
//! "Healthy" here is deliberately simple and local: an endpoint is
//! unhealthy only once it has failed
//! [`HealthTracker::UNHEALTHY_AFTER_CONSECUTIVE_FAILURES`] calls in a row,
//! and becomes healthy again the instant it succeeds once. `pool.rs`'s
//! failover prefers healthy endpoints first but still falls back to an
//! unhealthy one rather than giving up — a flaky endpoint is still worth
//! trying once everything else has failed.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Point-in-time health for one named endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndpointHealth {
    pub name: String,
    pub consecutive_failures: u32,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_failure_at: Option<DateTime<Utc>>,
    pub last_rtt_ms: Option<u64>,
    pub healthy: bool,
}

impl EndpointHealth {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            consecutive_failures: 0,
            last_success_at: None,
            last_failure_at: None,
            last_rtt_ms: None,
            healthy: true,
        }
    }
}

/// Thread-safe per-endpoint health table. Cheap to clone (just an
/// `Arc`-free `Mutex` wrapper here; `pool::Pool` owns one and shares it
/// behind its own `Arc`).
#[derive(Debug, Default)]
pub struct HealthTracker {
    entries: Mutex<HashMap<String, EndpointHealth>>,
}

impl HealthTracker {
    pub const UNHEALTHY_AFTER_CONSECUTIVE_FAILURES: u32 = 3;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_success(&self, name: &str, rtt: Duration) {
        let mut entries = self.entries.lock().expect("health mutex poisoned");
        let entry = entries
            .entry(name.to_string())
            .or_insert_with(|| EndpointHealth::new(name));
        entry.consecutive_failures = 0;
        entry.last_success_at = Some(Utc::now());
        entry.last_rtt_ms = Some(rtt.as_millis() as u64);
        entry.healthy = true;
    }

    pub fn record_failure(&self, name: &str) {
        let mut entries = self.entries.lock().expect("health mutex poisoned");
        let entry = entries
            .entry(name.to_string())
            .or_insert_with(|| EndpointHealth::new(name));
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        entry.last_failure_at = Some(Utc::now());
        entry.healthy = entry.consecutive_failures < Self::UNHEALTHY_AFTER_CONSECUTIVE_FAILURES;
    }

    pub fn is_healthy(&self, name: &str) -> bool {
        let entries = self.entries.lock().expect("health mutex poisoned");
        entries.get(name).map(|e| e.healthy).unwrap_or(true)
    }

    pub fn snapshot(&self) -> Vec<EndpointHealth> {
        let entries = self.entries.lock().expect("health mutex poisoned");
        let mut out: Vec<EndpointHealth> = entries.values().cloned().collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_healthy_before_any_call() {
        let tracker = HealthTracker::new();
        assert!(tracker.is_healthy("primary"));
    }

    #[test]
    fn becomes_unhealthy_after_threshold_consecutive_failures() {
        let tracker = HealthTracker::new();
        for _ in 0..HealthTracker::UNHEALTHY_AFTER_CONSECUTIVE_FAILURES {
            tracker.record_failure("primary");
        }
        assert!(!tracker.is_healthy("primary"));
    }

    #[test]
    fn one_success_resets_to_healthy() {
        let tracker = HealthTracker::new();
        for _ in 0..HealthTracker::UNHEALTHY_AFTER_CONSECUTIVE_FAILURES {
            tracker.record_failure("primary");
        }
        assert!(!tracker.is_healthy("primary"));
        tracker.record_success("primary", Duration::from_millis(42));
        assert!(tracker.is_healthy("primary"));

        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].last_rtt_ms, Some(42));
        assert_eq!(snapshot[0].consecutive_failures, 0);
    }
}
