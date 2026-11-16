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
#[derive(Debug, Clone)]
pub struct FileKillSwitch {
    path: KillFilePath,
}

impl FileKillSwitch {
    pub fn new(path: KillFilePath) -> Self {
        Self { path }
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
        notify::notify_trip(&trip);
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
}
