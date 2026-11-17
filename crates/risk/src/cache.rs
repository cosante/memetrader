//! Short-TTL in-memory cache so the same mint is not re-checked on every
//! snipe-speed call. Deliberately simple: a `Mutex<HashMap>`, the same
//! convention `rpc::health::HealthTracker` already uses for a small,
//! low-contention table. Not a dependency on `storage` for something
//! this short-lived and process-local — a process restart starting cold
//! is the correct behavior for a cache whose only job is avoiding
//! redundant checks within one running process, not durability.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use types::Mint;

use crate::RiskReport;

#[derive(Debug, Clone)]
struct Entry {
    inserted_at: Instant,
    report: RiskReport,
}

/// A cache of recent [`RiskReport`]s, each valid for `ttl` after it was
/// inserted.
#[derive(Debug)]
pub struct RiskCache {
    ttl: Duration,
    entries: Mutex<HashMap<Mint, Entry>>,
}

impl RiskCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// `Some` only when a report for `mint` was inserted less than `ttl`
    /// ago; an expired entry is evicted on the way out, not just ignored.
    pub fn get(&self, mint: &Mint) -> Option<RiskReport> {
        let mut entries = self.entries.lock().expect("risk cache mutex poisoned");
        let expired =
            matches!(entries.get(mint), Some(entry) if entry.inserted_at.elapsed() >= self.ttl);
        if expired {
            entries.remove(mint);
            return None;
        }
        entries.get(mint).map(|entry| entry.report.clone())
    }

    pub fn put(&self, mint: Mint, report: RiskReport) {
        let mut entries = self.entries.lock().expect("risk cache mutex poisoned");
        entries.insert(
            mint,
            Entry {
                inserted_at: Instant::now(),
                report,
            },
        );
    }

    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .expect("risk cache mutex poisoned")
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for RiskCache {
    fn default() -> Self {
        // 15s: long enough to dedupe snipe-speed repeat checks on the same
        // mint, short enough that an authority revoke or an LP burn a few
        // blocks later is reflected again quickly rather than staying
        // stale for minutes.
        Self::new(Duration::from_secs(15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn fixture_mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn fixture_report(mint: Mint) -> RiskReport {
        RiskReport::empty(mint)
    }

    #[test]
    fn a_fresh_entry_is_returned() {
        let cache = RiskCache::new(Duration::from_millis(200));
        let mint = fixture_mint();
        cache.put(mint, fixture_report(mint));
        assert!(cache.get(&mint).is_some());
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_miss_returns_none_without_panicking() {
        let cache = RiskCache::new(Duration::from_secs(60));
        assert!(cache.get(&fixture_mint()).is_none());
        assert!(cache.is_empty());
    }

    #[test]
    fn an_expired_entry_is_evicted_on_read() {
        let cache = RiskCache::new(Duration::from_millis(10));
        let mint = fixture_mint();
        cache.put(mint, fixture_report(mint));
        std::thread::sleep(Duration::from_millis(40));
        assert!(cache.get(&mint).is_none());
        assert!(cache.is_empty());
    }

    #[test]
    fn putting_a_new_report_for_the_same_mint_refreshes_its_ttl() {
        let cache = RiskCache::new(Duration::from_millis(60));
        let mint = fixture_mint();
        cache.put(mint, fixture_report(mint));
        std::thread::sleep(Duration::from_millis(30));
        cache.put(mint, fixture_report(mint));
        std::thread::sleep(Duration::from_millis(30));
        // 60ms after the *second* put, well under its own 60ms ttl, even
        // though 60ms have passed since the *first* put.
        assert!(cache.get(&mint).is_some());
    }
}
