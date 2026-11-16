//! Reconnect backoff that does not stampede paid gRPC quotas (or hammer a
//! free WSS endpoint into a rate limit). Full-jitter exponential backoff:
//! each delay is a *random* value between zero and the deterministic cap
//! for that attempt, per AWS's "Exponential Backoff and Jitter" writeup —
//! this is what keeps many reconnecting ingestors from all retrying in
//! lockstep right after a shared endpoint blips.

use std::time::Duration;

use rand::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackoffConfig {
    pub base_ms: u64,
    pub max_ms: u64,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            base_ms: 250,
            max_ms: 30_000,
        }
    }
}

/// Stateless full-jitter backoff: callers pass the attempt number they are
/// on (0-indexed) each time, rather than this type tracking mutable state
/// itself — one `ReconnectBackoff` can be shared (`Clone`, `Copy`) across
/// every reconnect loop in this crate without a lock.
#[derive(Debug, Clone, Copy)]
pub struct ReconnectBackoff {
    config: BackoffConfig,
}

impl ReconnectBackoff {
    pub fn new(config: BackoffConfig) -> Self {
        Self { config }
    }

    /// The deterministic cap for `attempt` (0-indexed), before jitter:
    /// `base * 2^attempt`, clamped to `max_ms`. Exposed separately from
    /// [`Self::next_delay`] so tests can assert the growth curve without
    /// fighting randomness.
    pub fn cap_for_attempt(&self, attempt: u32) -> Duration {
        let shift = attempt.min(32);
        let scaled = self.config.base_ms.saturating_mul(1u64 << shift);
        Duration::from_millis(scaled.min(self.config.max_ms))
    }

    /// A random delay in `[0, cap_for_attempt(attempt)]`. Never panics —
    /// a zero cap (e.g. `base_ms == 0`) just always returns zero. Samples
    /// a `u64` of milliseconds rather than a `Duration` directly: `rand`
    /// 0.8 does not implement `SampleUniform` for `std::time::Duration`.
    pub fn next_delay(&self, attempt: u32) -> Duration {
        let cap_ms = self
            .cap_for_attempt(attempt)
            .as_millis()
            .min(u64::MAX as u128) as u64;
        if cap_ms == 0 {
            return Duration::ZERO;
        }
        let jittered_ms = rand::thread_rng().gen_range(0..=cap_ms);
        Duration::from_millis(jittered_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_grows_exponentially_up_to_the_max() {
        let backoff = ReconnectBackoff::new(BackoffConfig {
            base_ms: 100,
            max_ms: 10_000,
        });
        assert_eq!(backoff.cap_for_attempt(0), Duration::from_millis(100));
        assert_eq!(backoff.cap_for_attempt(1), Duration::from_millis(200));
        assert_eq!(backoff.cap_for_attempt(2), Duration::from_millis(400));
        // 100 * 2^10 = 102_400, clamped to max_ms.
        assert_eq!(backoff.cap_for_attempt(10), Duration::from_millis(10_000));
    }

    #[test]
    fn next_delay_never_exceeds_its_cap() {
        let backoff = ReconnectBackoff::new(BackoffConfig {
            base_ms: 50,
            max_ms: 5_000,
        });
        for attempt in 0..8 {
            let cap = backoff.cap_for_attempt(attempt);
            for _ in 0..20 {
                let delay = backoff.next_delay(attempt);
                assert!(delay <= cap, "delay {delay:?} exceeded cap {cap:?}");
            }
        }
    }

    #[test]
    fn a_zero_base_never_delays() {
        let backoff = ReconnectBackoff::new(BackoffConfig {
            base_ms: 0,
            max_ms: 1_000,
        });
        assert_eq!(backoff.next_delay(0), Duration::ZERO);
        assert_eq!(backoff.next_delay(5), Duration::ZERO);
    }

    #[test]
    fn very_large_attempts_do_not_overflow_or_panic() {
        let backoff = ReconnectBackoff::new(BackoffConfig::default());
        let cap = backoff.cap_for_attempt(1_000);
        assert_eq!(cap, Duration::from_millis(backoff.config.max_ms));
        let _ = backoff.next_delay(1_000);
    }
}
