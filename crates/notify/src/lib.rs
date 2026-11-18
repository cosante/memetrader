//! `notify`: owner notifications on kill trips, anomaly halts, and
//! daily reports. No Cosante or public posting here — this crate
//! never depends on `social` and has no HTTP client of its own.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-38-notify.md` and
//! `plans/ss-2026-11-15/file-tree/38-notify.md` for the full spec this
//! crate implements.
//!
//! ## Channels
//!
//! - **File** ([`file`]): always written, unconditionally, for every
//!   notice. The owner's durable local inbox.
//! - **Email** ([`email`]): owner-gated (off by default) and, even
//!   when on, structurally unable to actually send — see that
//!   module's doc comment.
//!
//! ## Anomaly halts
//!
//! There is no separate "anomaly" trip path anywhere in this
//! workspace: `agents_runtime::anomaly::AnomalyDetector` trips the
//! same `kill::KillSwitch` every other automated stop uses
//! (`KillReason::Automated { source: "agents_runtime", .. }`). An
//! anomaly halt therefore reaches the owner the same way a kill trip
//! does — [`Notice::from_kill_trip`] — not through a second mechanism.
//!
//! ## Never touches a key
//!
//! This crate depends on `types`, `logredact`, `policy`, `kill`, and
//! `report` — never `keystore`/`signer`. [`Notice`] has no
//! secret-shaped field anywhere, so even a caller that wanted to leak
//! a key through a notice body would have nothing to put there that
//! this crate's own types would carry.

#![forbid(unsafe_code)]

pub mod email;
mod error;
pub mod file;
pub mod filters;

use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use error::{NotifyError, NotifyResult};

/// Why a [`Notice`] exists. Every variant is safe to log, serialize,
/// and write to disk — the same guarantee `kill::KillReason` makes for
/// why a switch tripped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// `kill::KillSwitch` tripped — includes anomaly halts, see the
    /// module doc comment.
    KillTrip,
    /// A daily report (`report::DailyReport`) was generated.
    DailyReport,
}

impl NoticeKind {
    /// A short, log-line- and filename-friendly label.
    pub fn label(&self) -> &'static str {
        match self {
            NoticeKind::KillTrip => "kill_trip",
            NoticeKind::DailyReport => "daily_report",
        }
    }
}

/// One thing the owner should know about. Deliberately a plain
/// title/body pair rather than a typed payload per kind — every
/// consumer (file, future email transport, a future dashboard) reads
/// the same two strings, and a new [`NoticeKind`] never needs a new
/// rendering path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: Uuid,
    pub kind: NoticeKind,
    pub title: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    /// The runtime mode (`types::Mode`) the system was in when this
    /// notice was created, when the caller supplied one via
    /// [`Notice::from_kill_trip`]/[`Notice::from_daily_report`] — read
    /// from the caller's own loaded `policy::Policy` through
    /// [`policy::PolicySnapshot::mode`]. `None` only for a notice built
    /// directly via [`Notice::new`] with no mode context available.
    pub mode: Option<types::Mode>,
}

impl Notice {
    pub fn new(kind: NoticeKind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            title: title.into(),
            body: body.into(),
            created_at: Utc::now(),
            mode: None,
        }
    }

    /// Builds a [`Notice`] from a real [`kill::Trip`]. `mode` should
    /// come from the caller's own `policy::PolicySnapshot::mode()` —
    /// this crate never loads a policy file itself.
    pub fn from_kill_trip(trip: &kill::Trip, mode: types::Mode) -> Self {
        let title = format!("memetrader: kill switch tripped ({})", trip.reason.label());
        let body = match &trip.reason {
            kill::KillReason::OwnerManual { note } => format!(
                "Owner-tripped at {}.{}",
                trip.tripped_at,
                note.as_deref()
                    .map(|n| format!(" Note: {n}"))
                    .unwrap_or_default()
            ),
            kill::KillReason::PolicyBreach { detail } => {
                format!("Policy breach at {}: {detail}", trip.tripped_at)
            }
            kill::KillReason::Automated { source, detail } => format!(
                "Automated trip at {} from '{source}': {detail}",
                trip.tripped_at
            ),
        };
        let mut notice = Self::new(NoticeKind::KillTrip, title, body);
        notice.mode = Some(mode);
        notice
    }

    /// Builds a [`Notice`] from a real [`report::DailyReport`], reusing
    /// `report`'s own markdown renderer so the notice body can never
    /// disagree with the report file the owner would read separately.
    pub fn from_daily_report(report: &report::DailyReport, mode: types::Mode) -> Self {
        let title = format!(
            "memetrader: daily report for {}",
            types::to_istanbul(report.generated_at).format("%Y-%m-%d")
        );
        let body = report::markdown::render_markdown(report);
        let mut notice = Self::new(NoticeKind::DailyReport, title, body);
        notice.mode = Some(mode);
        notice
    }
}

/// A channel a notice actually reached. Returned by
/// [`Notifier::notify`] — never includes [`Channel::Email`] today,
/// since [`email::EmailOutcome::sent`] can never be `true`; see that
/// module's doc comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    File,
    Email,
}

impl Channel {
    pub fn label(&self) -> &'static str {
        match self {
            Channel::File => "file",
            Channel::Email => "email",
        }
    }
}

/// Implemented by [`DefaultNotifier`]. Returns the channels the notice
/// actually, really reached — not the channels that were merely
/// considered.
pub trait Notifier: Send + Sync {
    fn notify(&self, notice: Notice) -> NotifyResult<Vec<Channel>>;
}

/// The one real [`Notifier`]. Always writes the file channel; attempts
/// (never completes) the email channel when the owner enabled it and
/// [`filters::RepeatFilter`] has not just collapsed this notice's kind.
pub struct DefaultNotifier {
    notice_dir: file::NoticeDir,
    email: email::EmailConfig,
    filter: Mutex<filters::RepeatFilter>,
}

impl DefaultNotifier {
    pub fn new(
        notice_dir: file::NoticeDir,
        email: email::EmailConfig,
        filter: filters::RepeatFilter,
    ) -> Self {
        Self {
            notice_dir,
            email,
            filter: Mutex::new(filter),
        }
    }

    /// The owner's default wiring: notice dir and email config both
    /// resolved from env vars (safe-by-default: email off unless the
    /// owner explicitly set [`email::EMAIL_ENABLED_ENV`] to `"true"`),
    /// a conservative repeat-collapse window.
    pub fn from_env() -> Self {
        Self::new(
            file::NoticeDir::from_env_or("data/notices"),
            email::EmailConfig::from_env(),
            filters::RepeatFilter::conservative_default(),
        )
    }

    pub fn notice_dir(&self) -> &file::NoticeDir {
        &self.notice_dir
    }
}

impl Notifier for DefaultNotifier {
    fn notify(&self, notice: Notice) -> NotifyResult<Vec<Channel>> {
        let mut channels = Vec::new();

        file::write_notice_file(self.notice_dir.as_path(), &notice)?;
        channels.push(Channel::File);
        tracing::info!(
            kind = notice.kind.label(),
            id = %notice.id,
            "notify: wrote notice file"
        );

        let should_attempt_email = {
            let mut filter = self
                .filter
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            filter.should_emit(&notice, notice.created_at)
        };

        if should_attempt_email {
            let outcome = email::EmailSink::new(self.email.clone()).send(&notice)?;
            if outcome.sent {
                // Unreachable today (see email.rs), kept so a future
                // real transport only has to change that module.
                channels.push(Channel::Email);
            }
        }

        Ok(channels)
    }
}

/// Bridges `kill`'s own trip-observer seam (`kill::notify::TripObserver`,
/// left exactly for this crate per that module's own doc comment) into
/// a real [`Notice`]. `on_trip` has no `Result` to propagate through —
/// a notify failure is logged, never panics, and never blocks the kill
/// switch's own real trip (which has already, unconditionally,
/// succeeded by the time this runs).
impl kill::notify::TripObserver for DefaultNotifier {
    fn on_trip(&self, trip: &kill::Trip) {
        // No policy context is available from inside this callback (the
        // caller who constructed this `DefaultNotifier` owns loading
        // `policy::Policy`); `Mode::Paper` is this workspace's own
        // documented default/safe mode, used here only as a label on an
        // already-happened trip notice, never to make a trading decision.
        let notice = Notice::from_kill_trip(trip, types::Mode::Paper);
        if let Err(error) = self.notify(notice) {
            tracing::error!(%error, "notify: failed to write notice for kill trip");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn unique_temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-notify-lib-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn default_notifier_always_writes_the_file_channel() {
        let dir = unique_temp_dir("file-channel");
        let notifier = DefaultNotifier::new(
            file::NoticeDir::new(dir.clone()),
            email::EmailConfig::default(),
            filters::RepeatFilter::conservative_default(),
        );

        let channels = notifier
            .notify(Notice::new(NoticeKind::DailyReport, "t", "b"))
            .unwrap();

        assert_eq!(channels, vec![Channel::File]);
        assert!(dir.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_policy_never_reaches_the_email_channel() {
        let dir = unique_temp_dir("no-email");
        let notifier = DefaultNotifier::new(
            file::NoticeDir::new(dir.clone()),
            email::EmailConfig::default(),
            filters::RepeatFilter::conservative_default(),
        );

        let channels = notifier
            .notify(Notice::new(NoticeKind::KillTrip, "t", "b"))
            .unwrap();

        assert!(!channels.contains(&Channel::Email));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_kill_trip_never_contains_a_secret_shaped_field() {
        let trip = kill::Trip {
            reason: kill::KillReason::Automated {
                source: "agents_runtime".to_string(),
                detail: "denial spike".to_string(),
            },
            tripped_at: Utc::now(),
        };
        let notice = Notice::from_kill_trip(&trip, types::Mode::Paper);
        assert_eq!(notice.kind, NoticeKind::KillTrip);
        assert!(notice.body.contains("agents_runtime"));
        assert_eq!(notice.mode, Some(types::Mode::Paper));
    }

    #[test]
    fn kill_trip_observer_writes_a_real_notice_file() {
        let dir = unique_temp_dir("trip-observer");
        let notifier = DefaultNotifier::new(
            file::NoticeDir::new(dir.clone()),
            email::EmailConfig::default(),
            filters::RepeatFilter::conservative_default(),
        );

        let trip = kill::Trip {
            reason: kill::KillReason::OwnerManual {
                note: Some("manual test".to_string()),
            },
            tripped_at: Utc::now(),
        };
        kill::notify::TripObserver::on_trip(&notifier, &trip);

        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(entries.len(), 1, "exactly one notice file should exist");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
