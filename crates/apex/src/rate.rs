//! Documented ApeX Omni rate budgets. Re-check these against ApeX's
//! current official docs at integration time — these are this crate's
//! best-effort record of the published limits, not a live-fetched
//! value.
//!
//! Three independent budgets, because ApeX documents three separate
//! ones: one shared public-endpoint budget, and two private-REST
//! budgets split by HTTP verb (an order POST is far more rate-limited
//! than a GET-only account query). `venues::RateLimiters` buckets by
//! [`types::Venue`] alone, so three *separate* `RateLimiters`
//! instances — not three entries in one — is how this crate keeps the
//! three budgets from sharing a bucket.

use std::sync::Arc;
use std::time::Duration;

use types::Venue;
use venues::{RateLimit, RateLimiters};

/// Public endpoints (tickers, instruments, funding): 600 requests per
/// 60 seconds.
pub const PUBLIC_CAPACITY: u32 = 600;
pub const PUBLIC_WINDOW: Duration = Duration::from_secs(60);

/// Private REST, POST (order submit/cancel): 300 requests per 60
/// seconds — the stricter of the two private budgets, since a POST
/// can move real money.
pub const PRIVATE_POST_CAPACITY: u32 = 300;

/// Private REST, GET (account/order/position queries): 600 requests
/// per 60 seconds.
pub const PRIVATE_GET_CAPACITY: u32 = 600;
pub const PRIVATE_WINDOW: Duration = Duration::from_secs(60);

pub fn public_rate_limit() -> RateLimit {
    RateLimit::new(PUBLIC_CAPACITY, PUBLIC_WINDOW)
}

pub fn private_post_rate_limit() -> RateLimit {
    RateLimit::new(PRIVATE_POST_CAPACITY, PRIVATE_WINDOW)
}

pub fn private_get_rate_limit() -> RateLimit {
    RateLimit::new(PRIVATE_GET_CAPACITY, PRIVATE_WINDOW)
}

/// All three of ApeX Omni's rate budgets, pre-configured and ready to
/// hand to [`crate::public::ApexPublicClient::new`] /
/// [`crate::private::ApexPrivateClient::new`]. One `Arc<RateLimiters>`
/// per budget, per this module's own doc comment on why they cannot
/// share a single `RateLimiters` instance.
#[derive(Clone)]
pub struct ApexRateBudgets {
    pub public: Arc<RateLimiters>,
    pub private_post: Arc<RateLimiters>,
    pub private_get: Arc<RateLimiters>,
}

impl ApexRateBudgets {
    /// Builds all three limiters, each configured for
    /// [`types::Venue::ApexOmni`] with this module's documented
    /// capacities.
    pub fn configured() -> Self {
        let public = Arc::new(RateLimiters::new());
        public.configure(Venue::ApexOmni, public_rate_limit());

        let private_post = Arc::new(RateLimiters::new());
        private_post.configure(Venue::ApexOmni, private_post_rate_limit());

        let private_get = Arc::new(RateLimiters::new());
        private_get.configure(Venue::ApexOmni, private_get_rate_limit());

        Self {
            public,
            private_post,
            private_get,
        }
    }
}

impl Default for ApexRateBudgets {
    fn default() -> Self {
        Self::configured()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_capacities_match_the_fp_24_spec() {
        assert_eq!(public_rate_limit().capacity, 600);
        assert_eq!(private_post_rate_limit().capacity, 300);
        assert_eq!(private_get_rate_limit().capacity, 600);
    }

    #[tokio::test]
    async fn the_three_budgets_are_independent_buckets() {
        let budgets = ApexRateBudgets::configured();
        // Draining the POST budget down to zero tokens must never
        // affect the GET budget's own count — they are genuinely
        // separate `RateLimiters` instances, not one shared bucket
        // keyed only by HTTP verb in name.
        for _ in 0..PRIVATE_POST_CAPACITY {
            budgets.private_post.acquire(Venue::ApexOmni).await;
        }
        let start = std::time::Instant::now();
        budgets.private_get.acquire(Venue::ApexOmni).await;
        assert!(
            start.elapsed() < Duration::from_millis(50),
            "an exhausted POST budget must not throttle a GET acquire"
        );
    }
}
