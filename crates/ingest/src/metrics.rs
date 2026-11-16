//! Events/sec, lag, reconnects — the counters a future `report`/`ops`
//! crate (and this crate's own README) expect to read back. Same
//! object-safe, atomics-under-`Arc` convention `rpc::metrics` uses for
//! `EndpointMetricsSnapshot`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IngestMetricsSnapshot {
    pub pool_updates_total: u64,
    pub trade_updates_total: u64,
    pub dropped_by_filter_total: u64,
    pub decode_errors_total: u64,
    pub reconnects_total: u64,
    pub latest_slot_lag: Option<u64>,
}

/// Shared, cheap-to-clone counters one ingestor updates as it runs.
/// `Default` starts every counter at zero and `started_at` at "now" —
/// callers that need a longer-lived clock (tests included) should hold
/// one `IngestMetrics` for the lifetime of the ingestor, not recreate it
/// per event.
#[derive(Debug)]
pub struct IngestMetrics {
    pool_updates_total: AtomicU64,
    trade_updates_total: AtomicU64,
    dropped_by_filter_total: AtomicU64,
    decode_errors_total: AtomicU64,
    reconnects_total: AtomicU64,
    latest_slot_lag: AtomicU64,
    has_lag_sample: std::sync::atomic::AtomicBool,
    started_at: Instant,
}

impl Default for IngestMetrics {
    fn default() -> Self {
        Self {
            pool_updates_total: AtomicU64::new(0),
            trade_updates_total: AtomicU64::new(0),
            dropped_by_filter_total: AtomicU64::new(0),
            decode_errors_total: AtomicU64::new(0),
            reconnects_total: AtomicU64::new(0),
            latest_slot_lag: AtomicU64::new(0),
            has_lag_sample: std::sync::atomic::AtomicBool::new(false),
            started_at: Instant::now(),
        }
    }
}

impl IngestMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_pool_update(&self) {
        self.pool_updates_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_trade_update(&self) {
        self.trade_updates_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_dropped_by_filter(&self) {
        self.dropped_by_filter_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_decode_error(&self) {
        self.decode_errors_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_reconnect(&self) {
        self.reconnects_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_slot_lag(&self, lag: u64) {
        self.latest_slot_lag.store(lag, Ordering::Relaxed);
        self.has_lag_sample.store(true, Ordering::Relaxed);
    }

    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// Events/sec across pool + trade updates since this metrics
    /// instance was created. `0.0` while uptime is still effectively
    /// zero, rather than dividing by a near-zero duration.
    pub fn events_per_second(&self) -> f64 {
        let elapsed = self.uptime().as_secs_f64();
        if elapsed <= 0.0 {
            return 0.0;
        }
        let total = self.pool_updates_total.load(Ordering::Relaxed)
            + self.trade_updates_total.load(Ordering::Relaxed);
        total as f64 / elapsed
    }

    pub fn snapshot(&self) -> IngestMetricsSnapshot {
        IngestMetricsSnapshot {
            pool_updates_total: self.pool_updates_total.load(Ordering::Relaxed),
            trade_updates_total: self.trade_updates_total.load(Ordering::Relaxed),
            dropped_by_filter_total: self.dropped_by_filter_total.load(Ordering::Relaxed),
            decode_errors_total: self.decode_errors_total.load(Ordering::Relaxed),
            reconnects_total: self.reconnects_total.load(Ordering::Relaxed),
            latest_slot_lag: self
                .has_lag_sample
                .load(Ordering::Relaxed)
                .then(|| self.latest_slot_lag.load(Ordering::Relaxed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_zero_with_no_lag_sample() {
        let metrics = IngestMetrics::new();
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.pool_updates_total, 0);
        assert_eq!(snapshot.trade_updates_total, 0);
        assert_eq!(snapshot.latest_slot_lag, None);
    }

    #[test]
    fn counters_accumulate_independently() {
        let metrics = IngestMetrics::new();
        metrics.record_pool_update();
        metrics.record_pool_update();
        metrics.record_trade_update();
        metrics.record_dropped_by_filter();
        metrics.record_decode_error();
        metrics.record_reconnect();
        metrics.record_slot_lag(42);

        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.pool_updates_total, 2);
        assert_eq!(snapshot.trade_updates_total, 1);
        assert_eq!(snapshot.dropped_by_filter_total, 1);
        assert_eq!(snapshot.decode_errors_total, 1);
        assert_eq!(snapshot.reconnects_total, 1);
        assert_eq!(snapshot.latest_slot_lag, Some(42));
    }

    #[test]
    fn events_per_second_is_zero_before_any_elapsed_time_is_meaningful() {
        let metrics = IngestMetrics::new();
        // No events recorded yet: rate is zero regardless of elapsed time.
        assert_eq!(metrics.events_per_second(), 0.0);
    }
}
