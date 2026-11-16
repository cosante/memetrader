//! Tracks the highest slot this ingest run has actually observed from a
//! transport, and how far behind that is from the real RPC tip
//! (`rpc::Confirmer::current_slot`). `metrics.rs` reports the lag this
//! type computes; `fanout`/callers decide what, if anything, to do when
//! it gets too large (e.g. prefer a different endpoint).

use std::sync::atomic::{AtomicU64, Ordering};

/// `0` doubles as "no slot observed yet" — real Solana slots start well
/// above zero, so this never collides with a genuine observation.
#[derive(Debug, Default)]
pub struct SlotClock {
    latest_observed: AtomicU64,
}

impl SlotClock {
    pub fn new() -> Self {
        Self {
            latest_observed: AtomicU64::new(0),
        }
    }

    /// Records `slot` as observed, but only ever moves forward — a
    /// reconnect that happens to replay an older slot never regresses
    /// the clock.
    pub fn record_slot(&self, slot: u64) {
        self.latest_observed.fetch_max(slot, Ordering::SeqCst);
    }

    pub fn latest(&self) -> Option<u64> {
        match self.latest_observed.load(Ordering::SeqCst) {
            0 => None,
            slot => Some(slot),
        }
    }

    /// How many slots behind `tip` this clock's latest observation is.
    /// `None` (not zero) when nothing has been observed yet, so callers
    /// can tell "unknown lag" apart from "caught up".
    pub fn lag_against(&self, tip: u64) -> Option<u64> {
        self.latest().map(|latest| tip.saturating_sub(latest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_no_observation() {
        let clock = SlotClock::new();
        assert_eq!(clock.latest(), None);
        assert_eq!(clock.lag_against(100), None);
    }

    #[test]
    fn records_and_reports_lag_against_a_later_tip() {
        let clock = SlotClock::new();
        clock.record_slot(90);
        assert_eq!(clock.latest(), Some(90));
        assert_eq!(clock.lag_against(100), Some(10));
    }

    #[test]
    fn never_regresses_on_an_older_replayed_slot() {
        let clock = SlotClock::new();
        clock.record_slot(100);
        clock.record_slot(50);
        assert_eq!(clock.latest(), Some(100));
    }

    #[test]
    fn lag_against_a_tip_behind_the_observed_slot_saturates_to_zero() {
        let clock = SlotClock::new();
        clock.record_slot(100);
        assert_eq!(clock.lag_against(10), Some(0));
    }
}
