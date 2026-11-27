//! `kill`: the owner's kill switch. Non-negotiable: once tripped, every
//! sender in this workspace (`lander`, `signer`, `launch`, ...) must
//! refuse new sends until the owner clears it. State is checked fresh
//! on every call — no in-process cache that could go stale across a
//! crash or a restart.
//!
//! The default action on any doubt is to stop: [`FileKillSwitch::trip`]
//! has no confirmation step and no automatic rollback. Clearing a trip
//! (`untrip`) exists only behind the `owner-unkill` cargo feature, which
//! no MCP/agent-facing binary in this workspace enables — see
//! `tests/agents_cannot_unkill.rs`. The [`KillSwitch`] trait itself has
//! no `untrip`/`clear` method at all, so a caller holding only `&dyn
//! KillSwitch` (which is what `signer`, FP-04, and friends should hold)
//! cannot reach it regardless of features.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-05-kill.md` and
//! `plans/ss-2026-11-15/file-tree/05-kill.md` for the full spec this
//! crate implements.

#![forbid(unsafe_code)]

pub mod cli;
mod error;
mod file;
pub mod notify;

use serde::{Deserialize, Serialize};
use types::ExchangeTimestamp;

pub use error::{KillError, KillResult};
pub use file::{KillFilePath, KILL_PATH_ENV};

/// Why the switch was tripped. Every variant is safe to log and to
/// serialize to the trip file; none of them can ever carry a key or
/// passphrase — there is no byte-string/secret-shaped field anywhere in
/// this enum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KillReason {
    /// The owner tripped it directly, e.g. via `memetrader-kill trip`.
    OwnerManual { note: Option<String> },
    /// The future `policy` crate (FP-06) decided to stop sends.
    PolicyBreach { detail: String },
    /// Any other automated caller. `source` should be a short stable
    /// label (`"signer"`, `"risk"`), not a sentence; kept free-text so
    /// this enum does not need a new variant for every future crate.
    Automated { source: String, detail: String },
}

impl KillReason {
    /// A short, log-line-friendly label for which variant this is.
    pub fn label(&self) -> &'static str {
        match self {
            KillReason::OwnerManual { .. } => "owner-manual",
            KillReason::PolicyBreach { .. } => "policy-breach",
            KillReason::Automated { .. } => "automated",
        }
    }
}

/// Anything that can originate a trip converts itself into a
/// [`KillReason`] so [`KillSwitch::trip`] never has to special-case who
/// is calling it. Implemented today by [`OwnerTrip`] (the CLI path),
/// [`PolicyBreachTrip`], and [`AutomatedTrip`]; future crates (e.g.
/// `policy`, FP-06) implement it the same way instead of this crate
/// growing a dependency on them.
pub trait KillSource {
    fn into_reason(self) -> KillReason;
}

/// The owner tripped the switch directly, with an optional free-text
/// note (e.g. from `memetrader-kill trip "rugged on pump.fun"`).
#[derive(Debug, Clone, Default)]
pub struct OwnerTrip(pub Option<String>);

impl KillSource for OwnerTrip {
    fn into_reason(self) -> KillReason {
        KillReason::OwnerManual { note: self.0 }
    }
}

/// A policy-layer breach (rug/honeypot detector, cap exceeded, ...).
#[derive(Debug, Clone)]
pub struct PolicyBreachTrip(pub String);

impl KillSource for PolicyBreachTrip {
    fn into_reason(self) -> KillReason {
        KillReason::PolicyBreach { detail: self.0 }
    }
}

/// Any other automated caller.
#[derive(Debug, Clone)]
pub struct AutomatedTrip {
    pub source: String,
    pub detail: String,
}

impl KillSource for AutomatedTrip {
    fn into_reason(self) -> KillReason {
        KillReason::Automated {
            source: self.source,
            detail: self.detail,
        }
    }
}

/// One trip event: why, and when (always UTC; see `types::time` for why
/// comparisons never use Istanbul local time — that conversion is a
/// display-only concern for `cli::describe` and future reports).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trip {
    pub reason: KillReason,
    pub tripped_at: chrono::DateTime<chrono::Utc>,
}

impl Trip {
    fn now(reason: KillReason) -> Self {
        Self {
            reason,
            tripped_at: ExchangeTimestamp::now().0,
        }
    }
}

/// Current state of a kill switch: either clear, or tripped with the
/// recorded [`Trip`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KillState {
    pub trip: Option<Trip>,
}

impl KillState {
    pub fn is_tripped(&self) -> bool {
        self.trip.is_some()
    }
}

/// A kill switch: something every sender in this workspace must check
/// immediately before signing or broadcasting anything. `trip` is the
/// only mutating method on this trait — see the module doc comment for
/// why clearing a trip is deliberately not part of it.
pub trait KillSwitch {
    /// Read the current state fresh — never cached.
    fn state(&self) -> KillResult<KillState>;

    /// Trip the switch for `reason`. Idempotent: tripping an
    /// already-tripped switch overwrites the recorded reason/timestamp
    /// with the newest one rather than erroring, since the only thing a
    /// sender checking `is_tripped` cares about is that it is tripped
    /// at all.
    fn trip(&self, reason: KillReason) -> KillResult<Trip>;

    /// Convenience: `state()?.is_tripped()`.
    fn is_tripped(&self) -> KillResult<bool> {
        Ok(self.state()?.is_tripped())
    }
}

/// File-backed [`KillSwitch`]: the trip file's presence on disk, not
/// any in-memory flag, is the single source of truth. Every process
/// (signer, lander, launch, the owner CLI, ...) that constructs one of
/// these against the same path sees the same state immediately,
/// including across a crash or a fresh restart.
///
/// MEME-2: `trip` used to call a hardcoded, module-private
/// `notify::notify_trip` (itself hardcoded to
/// [`notify::TracingTripObserver`]), so [`notify::TripObserver`]'s own
/// documented extension seam — letting a real `notify` crate (file +
/// email to the owner) learn about a trip — was unreachable from any
/// binary. `FileKillSwitch` now holds an `Arc<dyn TripObserver>`
/// (defaulting to [`notify::TracingTripObserver`] via [`Self::new`]/
/// [`Self::at_default_path`], so every existing call site keeps
/// today's tracing-only behavior unchanged), and [`Self::with_observer`]
/// lets a binary that depends on a real notifier (e.g. `notify`'s
/// `DefaultNotifier`) wire it in instead.
#[derive(Clone)]
pub struct FileKillSwitch {
    path: KillFilePath,
    observer: std::sync::Arc<dyn notify::TripObserver>,
}

impl std::fmt::Debug for FileKillSwitch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileKillSwitch")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl FileKillSwitch {
    /// Same default behavior as before this type grew an injectable
    /// observer: trips are logged via [`notify::TracingTripObserver`]
    /// only. See [`Self::with_observer`] to wire a different one.
    pub fn new(path: KillFilePath) -> Self {
        Self::with_observer(path, std::sync::Arc::new(notify::TracingTripObserver))
    }

    /// Like [`Self::new`], but notifies `observer` instead of (or, if
    /// the observer itself fans out, in addition to)
    /// [`notify::TracingTripObserver`] on every trip.
    pub fn with_observer(
        path: KillFilePath,
        observer: std::sync::Arc<dyn notify::TripObserver>,
    ) -> Self {
        Self { path, observer }
    }

    /// Resolve from [`KILL_PATH_ENV`], falling back to `data/KILL`. The
    /// path every binary uses unless the owner overrides it.
    pub fn at_default_path() -> Self {
        Self::new(KillFilePath::from_env_or("data/KILL"))
    }

    pub fn path(&self) -> &KillFilePath {
        &self.path
    }
}

impl KillSwitch for FileKillSwitch {
    fn state(&self) -> KillResult<KillState> {
        let trip = file::read_trip(self.path.as_path())?;
        Ok(KillState { trip })
    }

    fn trip(&self, reason: KillReason) -> KillResult<Trip> {
        let trip = Trip::now(reason);
        file::write_trip(self.path.as_path(), &trip)?;
        self.observer.on_trip(&trip);
        Ok(trip)
    }
}

/// Clears a trip. **Only compiled in with the `owner-unkill` feature.**
/// No MCP/agent-facing binary in this workspace enables that feature —
/// an agent holding only `&dyn KillSwitch` cannot reach this method
/// even when the feature happens to be on, since it is an inherent
/// method on the concrete type, not part of the trait.
#[cfg(feature = "owner-unkill")]
impl FileKillSwitch {
    pub fn untrip(&self) -> KillResult<()> {
        file::remove_trip(self.path.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-kill-lib-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn fresh_switch_is_not_tripped() {
        let path = unique_temp_path("fresh");
        let switch = FileKillSwitch::new(KillFilePath::new(path));
        assert!(!switch.is_tripped().unwrap());
    }

    #[test]
    fn trip_then_state_reports_tripped_with_reason() {
        let path = unique_temp_path("tripped");
        let switch = FileKillSwitch::new(KillFilePath::new(path.clone()));

        switch
            .trip(OwnerTrip(Some("manual test".into())).into_reason())
            .unwrap();

        let state = switch.state().unwrap();
        assert!(state.is_tripped());
        assert_eq!(state.trip.unwrap().reason.label(), "owner-manual");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_second_switch_against_the_same_path_sees_the_trip() {
        let path = unique_temp_path("shared");
        let first = FileKillSwitch::new(KillFilePath::new(path.clone()));
        first
            .trip(PolicyBreachTrip("cap exceeded".into()).into_reason())
            .unwrap();

        let second = FileKillSwitch::new(KillFilePath::new(path.clone()));
        assert!(second.is_tripped().unwrap());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tripping_twice_overwrites_the_recorded_reason() {
        let path = unique_temp_path("retrip");
        let switch = FileKillSwitch::new(KillFilePath::new(path.clone()));

        switch
            .trip(PolicyBreachTrip("first".into()).into_reason())
            .unwrap();
        switch
            .trip(
                AutomatedTrip {
                    source: "risk".into(),
                    detail: "second".into(),
                }
                .into_reason(),
            )
            .unwrap();

        let state = switch.state().unwrap();
        assert_eq!(state.trip.unwrap().reason.label(), "automated");

        let _ = std::fs::remove_file(&path);
    }

    /// MEME-2 guard: a `FileKillSwitch` built with `with_observer` must
    /// actually call that observer on trip, not only the hardcoded
    /// `TracingTripObserver` — proving the extension seam this crate's
    /// `notify` module always documented is now reachable from outside.
    #[test]
    fn with_observer_notifies_the_injected_observer_on_trip() {
        use notify::TripObserver;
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

        let path = unique_temp_path("observer");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observer = Arc::new(RecordingObserver { seen: seen.clone() });
        let switch = FileKillSwitch::with_observer(KillFilePath::new(path.clone()), observer);

        switch
            .trip(OwnerTrip(Some("owner pulled it".into())).into_reason())
            .unwrap();

        let recorded = seen.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].label(), "owner-manual");

        let _ = std::fs::remove_file(&path);
    }
}
