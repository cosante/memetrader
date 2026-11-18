//! FP-38 acceptance test: "Email is not sent in default policy."
//!
//! `EmailConfig::default()` (and `EmailConfig::from_env()` with no
//! owner env vars set) must leave the email channel both unattempted
//! and unsent, and `DefaultNotifier::notify` must never report
//! `Channel::Email` as reached for either.

use notify::email::{EmailConfig, EmailSink};
use notify::{Channel, DefaultNotifier, Notice, NoticeKind, Notifier};

fn unique_temp_dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-notify-it-no-email-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn default_email_config_is_disabled_and_never_sends() {
    let config = EmailConfig::default();
    assert!(!config.enabled);

    let outcome = EmailSink::new(config)
        .send(&Notice::new(NoticeKind::DailyReport, "t", "b"))
        .unwrap();
    assert!(!outcome.attempted);
    assert!(!outcome.sent);
}

#[test]
fn env_default_with_no_owner_env_vars_set_is_disabled() {
    // Guard against a leftover env var from another test in this
    // binary (tests run in threads within one process by default).
    std::env::remove_var(notify::email::EMAIL_ENABLED_ENV);
    std::env::remove_var(notify::email::EMAIL_TO_ENV);

    let config = EmailConfig::from_env();
    assert!(!config.enabled);
    assert!(config.to.is_none());
}

#[test]
fn default_notifier_reports_only_the_file_channel() {
    let dir = unique_temp_dir("notifier");
    let notifier = DefaultNotifier::new(
        notify::file::NoticeDir::new(dir.clone()),
        EmailConfig::default(),
        notify::filters::RepeatFilter::conservative_default(),
    );

    let channels = notifier
        .notify(Notice::new(NoticeKind::KillTrip, "t", "b"))
        .unwrap();

    assert_eq!(channels, vec![Channel::File]);
    assert!(!channels.contains(&Channel::Email));

    let _ = std::fs::remove_dir_all(&dir);
}
