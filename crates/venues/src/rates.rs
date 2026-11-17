//! Token-bucket rate limiter, one bucket per venue, so a caller talking
//! to a slow or strict venue backs off instead of overrunning that
//! venue's documented rate limit — `apex`'s own `src/rate.rs` (FP-24,
//! "documented 600/60s and private 300 POST / 600 GET budgets") is the
//! first real caller this exists for; [`http::HttpClient`](crate::http::HttpClient)
//! calls [`RateLimiters::acquire`] before every request.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use types::Venue;

/// One venue's configured budget: `capacity` tokens, refilled
/// continuously (not in one lump) over `refill_window`.
#[derive(Debug, Clone, Copy)]
pub struct RateLimit {
    pub capacity: u32,
    pub refill_window: Duration,
}

impl RateLimit {
    pub fn new(capacity: u32, refill_window: Duration) -> Self {
        Self {
            capacity,
            refill_window,
        }
    }

    /// Tokens added per nanosecond of real time. `refill_window` of
    /// zero would make this infinite; callers are expected to configure
    /// a real positive window, so this floors at 1 nanosecond rather
    /// than panicking or dividing by zero.
    fn tokens_per_nanos(self) -> f64 {
        self.capacity as f64 / self.refill_window.as_nanos().max(1) as f64
    }
}

struct Bucket {
    limit: RateLimit,
    tokens: f64,
    last_refill: Instant,
}

impl Bucket {
    fn new(limit: RateLimit) -> Self {
        Self {
            limit,
            tokens: limit.capacity as f64,
            last_refill: Instant::now(),
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_refill);
        if elapsed.is_zero() {
            return;
        }
        let added = elapsed.as_nanos() as f64 * self.limit.tokens_per_nanos();
        self.tokens = (self.tokens + added).min(self.limit.capacity as f64);
        self.last_refill = now;
    }

    /// Consumes one token if available (returning `None`), or reports
    /// how much longer the caller must wait for one (returning
    /// `Some(duration)`) without consuming anything yet.
    fn try_take_one(&mut self, now: Instant) -> Option<Duration> {
        self.refill(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            None
        } else {
            let needed = 1.0 - self.tokens;
            let nanos = (needed / self.limit.tokens_per_nanos()).ceil();
            Some(Duration::from_nanos(nanos as u64))
        }
    }
}

/// Per-venue token-bucket limiters, shared behind an `Arc` by every
/// `HttpClient` talking to the same process-wide venue set. A venue with
/// no [`RateLimiters::configure`] call is never throttled — this crate
/// does not invent a default limit on a caller's behalf, since the real
/// documented budget differs per venue and belongs in that venue
/// client's own config (e.g. `apex::config`).
pub struct RateLimiters {
    buckets: Mutex<HashMap<Venue, Bucket>>,
}

impl RateLimiters {
    pub fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Sets (or replaces) `venue`'s budget, starting it full.
    pub fn configure(&self, venue: Venue, limit: RateLimit) {
        let mut buckets = self.buckets.lock().expect("rate limiter mutex poisoned");
        buckets.insert(venue, Bucket::new(limit));
    }

    /// Blocks until one token for `venue` is available, then consumes
    /// it. Delays via `tokio::time::sleep` rather than ever letting a
    /// caller exceed the configured budget.
    pub async fn acquire(&self, venue: Venue) {
        loop {
            let wait = {
                let mut buckets = self.buckets.lock().expect("rate limiter mutex poisoned");
                match buckets.get_mut(&venue) {
                    Some(bucket) => bucket.try_take_one(Instant::now()),
                    None => return,
                }
            };
            match wait {
                None => return,
                Some(duration) => tokio::time::sleep(duration).await,
            }
        }
    }
}

impl Default for RateLimiters {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_bucket_starts_full_and_takes_without_waiting() {
        let mut bucket = Bucket::new(RateLimit::new(2, Duration::from_secs(1)));
        let now = Instant::now();
        assert!(bucket.try_take_one(now).is_none());
        assert!(bucket.try_take_one(now).is_none());
    }

    #[test]
    fn an_exhausted_bucket_reports_a_positive_wait_instead_of_erroring() {
        let mut bucket = Bucket::new(RateLimit::new(1, Duration::from_secs(1)));
        let now = Instant::now();
        assert!(bucket.try_take_one(now).is_none());
        let wait = bucket.try_take_one(now).expect("bucket should be empty");
        assert!(wait > Duration::ZERO);
        assert!(wait <= Duration::from_secs(1));
    }

    #[test]
    fn refill_adds_tokens_proportional_to_elapsed_time_not_all_at_once() {
        let mut bucket = Bucket::new(RateLimit::new(10, Duration::from_secs(10)));
        let start = Instant::now();
        // Drain it.
        for _ in 0..10 {
            assert!(bucket.try_take_one(start).is_none());
        }
        assert!(bucket.try_take_one(start).is_some());

        // Half the window later, roughly half the capacity should have
        // refilled (5 tokens), not the full 10.
        let half_window_later = start + Duration::from_secs(5);
        let mut taken = 0;
        while bucket.try_take_one(half_window_later).is_none() {
            taken += 1;
        }
        assert!((4..=6).contains(&taken), "expected ~5 tokens, took {taken}");
    }

    #[test]
    fn an_unconfigured_venue_is_never_throttled() {
        // `acquire` on an unconfigured venue returns immediately; this
        // is covered end-to-end (async) in `tests/rate_limit.rs`, this
        // unit test only checks the synchronous bucket lookup path.
        let limiters = RateLimiters::new();
        let buckets = limiters.buckets.lock().unwrap();
        assert!(buckets.get(&Venue::Jupiter).is_none());
    }
}
