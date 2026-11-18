//! Optional email, off until the owner sets a flag.
//!
//! **Structurally cannot send a real email.** This crate's `Cargo.toml`
//! names no SMTP/HTTP client dependency anywhere — the same "no real
//! outbound from agent-written code" discipline `social`'s crate doc
//! comment already establishes for X/Telegram/Cosante posting.
//! [`EmailSink::send`] is real code: it honestly checks
//! [`EmailConfig::enabled`] and `to`, and composes a would-be message,
//! but [`EmailOutcome::sent`] can never become `true` anywhere in this
//! module, default policy or not — there is no path to a real mail
//! transport, enabled or disabled. See `tests/default_no_email.rs` and
//! this crate's `README.md`.

use serde::{Deserialize, Serialize};

use crate::error::NotifyResult;
use crate::Notice;

/// Owner-set switch for the email channel. Off by default — the owner
/// is the only one who can flip [`EmailConfig::enabled`], by
/// constructing (or env-loading, via [`EmailConfig::from_env`]) a
/// non-default value; nothing in this crate's own code ever does it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EmailConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub to: Option<String>,
}

/// Env var the owner may set to turn the email channel on. Anything
/// other than exactly `"true"` (case-sensitive) leaves it off, the
/// same fail-safe-closed convention `kill`'s `owner-unkill` feature
/// uses: the default on any doubt is to stay off, not to guess.
pub const EMAIL_ENABLED_ENV: &str = "MEMETRADER_NOTIFY_EMAIL_ENABLED";
/// Env var for the single recipient address, read only when
/// [`EMAIL_ENABLED_ENV`] is `"true"`.
pub const EMAIL_TO_ENV: &str = "MEMETRADER_NOTIFY_EMAIL_TO";

impl EmailConfig {
    /// Read the owner's two env vars. Missing or any-other-value means
    /// disabled — never a hidden default recipient.
    pub fn from_env() -> Self {
        let enabled = std::env::var(EMAIL_ENABLED_ENV)
            .map(|v| v == "true")
            .unwrap_or(false);
        let to = std::env::var(EMAIL_TO_ENV)
            .ok()
            .filter(|v| !v.trim().is_empty());
        Self { enabled, to }
    }
}

/// What a real send attempt would have looked like. `sent` is always
/// `false` in this crate — see the module doc comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailOutcome {
    /// `true` only when the owner enabled the channel, configured a
    /// recipient, *and* this notice passed [`crate::filters::RepeatFilter`]
    /// — i.e. a real transport, if one existed, would have been asked
    /// to send.
    pub attempted: bool,
    /// Always `false`. Kept as its own field (not just the negation of
    /// `attempted`) so a future real transport can flip only this one
    /// without changing this struct's shape.
    pub sent: bool,
    pub reason: String,
}

/// The one [`EmailOutcome`]-producing sink this crate has.
pub struct EmailSink {
    config: EmailConfig,
}

impl EmailSink {
    pub fn new(config: EmailConfig) -> Self {
        Self { config }
    }

    /// Never returns `Err` today (there is no I/O to fail on with no
    /// transport wired in) — kept fallible because a real transport
    /// would need to be.
    pub fn send(&self, notice: &Notice) -> NotifyResult<EmailOutcome> {
        if !self.config.enabled {
            return Ok(EmailOutcome {
                attempted: false,
                sent: false,
                reason: "email channel disabled in owner policy".to_string(),
            });
        }
        if self.config.to.is_none() {
            return Ok(EmailOutcome {
                attempted: false,
                sent: false,
                reason: "email enabled but no recipient configured".to_string(),
            });
        }

        tracing::warn!(
            kind = notice.kind.label(),
            "notify: email channel enabled but this crate has no mail transport \
             dependency; the notice was not actually sent"
        );
        Ok(EmailOutcome {
            attempted: true,
            sent: false,
            reason: "no email transport wired into this crate (structural, see README.md)"
                .to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoticeKind;

    fn notice() -> Notice {
        Notice::new(NoticeKind::KillTrip, "t", "b")
    }

    #[test]
    fn default_config_is_disabled() {
        let config = EmailConfig::default();
        assert!(!config.enabled);
        assert!(config.to.is_none());
    }

    #[test]
    fn disabled_config_never_attempts() {
        let sink = EmailSink::new(EmailConfig::default());
        let outcome = sink.send(&notice()).unwrap();
        assert!(!outcome.attempted);
        assert!(!outcome.sent);
    }

    #[test]
    fn enabled_with_no_recipient_still_never_attempts() {
        let sink = EmailSink::new(EmailConfig {
            enabled: true,
            to: None,
        });
        let outcome = sink.send(&notice()).unwrap();
        assert!(!outcome.attempted);
        assert!(!outcome.sent);
    }

    #[test]
    fn enabled_with_recipient_attempts_but_never_sends() {
        let sink = EmailSink::new(EmailConfig {
            enabled: true,
            to: Some("owner@example.com".to_string()),
        });
        let outcome = sink.send(&notice()).unwrap();
        assert!(outcome.attempted);
        assert!(!outcome.sent, "email must never structurally send");
    }
}
