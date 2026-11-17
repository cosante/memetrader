//! `RateLimiters` delays a caller that exceeds a venue's configured
//! budget rather than ever letting it overrun that budget.

use std::time::Duration;

use types::Venue;
use venues::rates::{RateLimit, RateLimiters};

#[tokio::test(start_paused = true)]
async fn a_burst_past_capacity_is_delayed_not_let_through() {
    let limiters = RateLimiters::new();
    limiters.configure(Venue::ApexOmni, RateLimit::new(2, Duration::from_secs(1)));

    let start = tokio::time::Instant::now();

    // The first two acquisitions are within budget: immediate.
    limiters.acquire(Venue::ApexOmni).await;
    limiters.acquire(Venue::ApexOmni).await;
    assert_eq!(
        tokio::time::Instant::now(),
        start,
        "the first two tokens (within the configured capacity) must not be delayed"
    );

    // The third exceeds the 2-per-second budget: it must wait for a
    // refill rather than erroring or silently proceeding.
    limiters.acquire(Venue::ApexOmni).await;
    assert!(
        tokio::time::Instant::now() > start,
        "a third acquisition past capacity must have waited for the bucket to refill"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unconfigured_venue_is_never_throttled() {
    let limiters = RateLimiters::new();
    let start = tokio::time::Instant::now();

    // No `configure` call for this venue: every acquisition must return
    // immediately, any number of times.
    for _ in 0..50 {
        limiters.acquire(Venue::Raydium).await;
    }

    assert_eq!(tokio::time::Instant::now(), start);
}

#[tokio::test(start_paused = true)]
async fn two_venues_have_independent_budgets() {
    let limiters = RateLimiters::new();
    limiters.configure(Venue::Pump, RateLimit::new(1, Duration::from_secs(1)));
    limiters.configure(Venue::Jupiter, RateLimit::new(1, Duration::from_secs(1)));

    let start = tokio::time::Instant::now();

    // Exhaust Pump's single token.
    limiters.acquire(Venue::Pump).await;
    // Jupiter's independent budget must still allow an immediate token.
    limiters.acquire(Venue::Jupiter).await;

    assert_eq!(
        tokio::time::Instant::now(),
        start,
        "exhausting Pump's budget must never delay an unrelated Jupiter acquisition"
    );
}
