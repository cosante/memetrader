//! Error-rate and denial-spike hooks that trip the kill switch. A
//! single denial (one quota hit, one vote-required refusal) is normal
//! and expected — a *spike* of them in a short window usually means
//! something upstream is misbehaving (a strategy looping on a refused
//! action, a compromised agent hammering the guard) and is worth
//! stopping everything over, the same "default action on any doubt is
//! to stop" principle `kill`'s own module doc comment states.

use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use kill::KillSource;

use crate::error::AgentResult;

/// Sliding-window counters for denials (a `guard` call refused) and
/// errors (the caller's own action failed after `guard` allowed it).
pub struct AnomalyDetector {
    window: Duration,
    denial_spike_threshold: u32,
    error_rate_threshold: u32,
    denials: Mutex<Vec<DateTime<Utc>>>,
    errors: Mutex<Vec<DateTime<Utc>>>,
}

impl AnomalyDetector {
    pub fn new(window: Duration, denial_spike_threshold: u32, error_rate_threshold: u32) -> Self {
        Self {
            window,
            denial_spike_threshold,
            error_rate_threshold,
            denials: Mutex::new(Vec::new()),
            errors: Mutex::new(Vec::new()),
        }
    }

    /// `DECISIONS.md`-sized default: 5 denials or 5 errors inside a
    /// 5-minute window trips the switch. Deliberately small — this is
    /// a tripwire against a misbehaving loop, not a generous allowance.
    pub fn conservative_default() -> Self {
        Self::new(Duration::minutes(5), 5, 5)
    }

    pub fn record_denial(&self, at: DateTime<Utc>) {
        self.denials
            .lock()
            .expect("anomaly mutex poisoned")
            .push(at);
    }

    pub fn record_error(&self, at: DateTime<Utc>) {
        self.errors.lock().expect("anomaly mutex poisoned").push(at);
    }

    fn count_within_window(
        entries: &Mutex<Vec<DateTime<Utc>>>,
        window: Duration,
        now: DateTime<Utc>,
    ) -> u32 {
        let mut guard = entries.lock().expect("anomaly mutex poisoned");
        let cutoff = now - window;
        guard.retain(|&t| t >= cutoff);
        guard.len() as u32
    }

    /// Checks both counters against their thresholds and trips
    /// `kill_switch` (via an [`kill::AutomatedTrip`] labeled
    /// `"agents_runtime"`) if either is at or past it. Returns `true`
    /// if it tripped the switch this call, `false` if everything is
    /// still within bounds. Idempotent to call repeatedly — tripping
    /// an already-tripped switch just overwrites the recorded reason
    /// (see `kill::KillSwitch::trip`'s own doc comment).
    pub fn check_and_trip(
        &self,
        kill_switch: &dyn kill::KillSwitch,
        now: DateTime<Utc>,
    ) -> AgentResult<bool> {
        let denial_count = Self::count_within_window(&self.denials, self.window, now);
        let error_count = Self::count_within_window(&self.errors, self.window, now);

        if denial_count >= self.denial_spike_threshold {
            kill_switch.trip(
                kill::AutomatedTrip {
                    source: "agents_runtime".to_string(),
                    detail: format!(
                        "denial spike: {denial_count} denials in the last {} minutes",
                        self.window.num_minutes()
                    ),
                }
                .into_reason(),
            )?;
            return Ok(true);
        }

        if error_count >= self.error_rate_threshold {
            kill_switch.trip(
                kill::AutomatedTrip {
                    source: "agents_runtime".to_string(),
                    detail: format!(
                        "error rate spike: {error_count} errors in the last {} minutes",
                        self.window.num_minutes()
                    ),
                }
                .into_reason(),
            )?;
            return Ok(true);
        }

        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kill::{FileKillSwitch, KillFilePath, KillSwitch};

    fn fresh_switch(dir: &tempfile::TempDir) -> FileKillSwitch {
        FileKillSwitch::new(KillFilePath::new(dir.path().join("KILL")))
    }

    #[test]
    fn below_threshold_does_not_trip() {
        let dir = tempfile::tempdir().unwrap();
        let switch = fresh_switch(&dir);
        let detector = AnomalyDetector::new(Duration::minutes(5), 5, 5);
        let now = Utc::now();
        for _ in 0..4 {
            detector.record_denial(now);
        }
        assert!(!detector.check_and_trip(&switch, now).unwrap());
        assert!(!switch.is_tripped().unwrap());
    }

    #[test]
    fn a_denial_spike_trips_the_switch() {
        let dir = tempfile::tempdir().unwrap();
        let switch = fresh_switch(&dir);
        let detector = AnomalyDetector::new(Duration::minutes(5), 5, 5);
        let now = Utc::now();
        for _ in 0..5 {
            detector.record_denial(now);
        }
        assert!(detector.check_and_trip(&switch, now).unwrap());
        assert!(switch.is_tripped().unwrap());
    }

    #[test]
    fn denials_outside_the_window_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let switch = fresh_switch(&dir);
        let detector = AnomalyDetector::new(Duration::minutes(5), 5, 5);
        let old = Utc::now() - Duration::minutes(30);
        for _ in 0..10 {
            detector.record_denial(old);
        }
        assert!(!detector.check_and_trip(&switch, Utc::now()).unwrap());
    }
}
