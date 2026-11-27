//! Hook so a `report`/`notify` crate can learn a trip happened and tell
//! the owner, without this crate depending on it.
//!
//! By default, every trip is logged through `logredact` (same
//! redaction every other binary in this workspace gets) via
//! [`TracingTripObserver`] — see [`crate::FileKillSwitch::new`].
//! [`crate::FileKillSwitch::with_observer`] (MEME-2) lets a binary that
//! depends on `notify` hand in `notify::DefaultNotifier` (or any other
//! [`TripObserver`]) instead, so a real trip can produce a durable
//! file/email notice rather than only a tracing log line.

use crate::Trip;

/// Something that wants to know whenever a [`Trip`] happens. Never
/// receives a key or passphrase — [`Trip`] cannot carry either.
pub trait TripObserver: Send + Sync {
    fn on_trip(&self, trip: &Trip);
}

/// The default observer: one structured `tracing::error!` line per
/// trip. Passes through `logredact`'s redacting layer exactly like any
/// other log line in this workspace.
#[derive(Debug, Clone, Copy, Default)]
pub struct TracingTripObserver;

impl TripObserver for TracingTripObserver {
    fn on_trip(&self, trip: &Trip) {
        tracing::error!(
            reason_kind = trip.reason.label(),
            tripped_at = %trip.tripped_at,
            "kill switch tripped"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KillReason;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct RecordingObserver {
        seen: Arc<Mutex<Vec<KillReason>>>,
    }

    impl TripObserver for RecordingObserver {
        fn on_trip(&self, trip: &Trip) {
            self.seen.lock().unwrap().push(trip.reason.clone());
        }
    }

    #[test]
    fn a_custom_observer_can_be_implemented_and_called_directly() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observer = RecordingObserver { seen: seen.clone() };
        let trip = Trip::now(KillReason::OwnerManual {
            note: Some("owner pulled it".into()),
        });

        observer.on_trip(&trip);

        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn tracing_observer_does_not_panic() {
        let trip = Trip::now(KillReason::Automated {
            source: "risk".into(),
            detail: "drawdown".into(),
        });
        // No subscriber installed in this test process; `tracing` macros
        // are no-ops without one. This just proves the call path is
        // panic-free regardless.
        TracingTripObserver.on_trip(&trip);
    }
}
