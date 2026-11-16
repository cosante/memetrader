//! Hook so a future `report`/`notify` crate (FP-37/FP-38, not yet built)
//! can learn a trip happened and tell the owner, without this crate
//! depending on either of them.
//!
//! For now, every trip is logged through `logredact` (same redaction
//! every other binary in this workspace gets) via [`TracingTripObserver`],
//! the one [`TripObserver`] this crate wires up on its own. When
//! `notify` exists it can implement [`TripObserver`] itself (e.g. to
//! push a message to the owner) and be handed to
//! [`crate::FileKillSwitch`] in place of, or alongside, the tracing one
//! — this module's trait is the seam for that, not a hard dependency.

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

/// Called by [`crate::FileKillSwitch::trip`] after a successful write.
pub(crate) fn notify_trip(trip: &Trip) {
    TracingTripObserver.on_trip(trip);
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
