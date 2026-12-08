//! The owner's one on/off switch for real sends, independent of
//! [`types::Mode`] (a caller-set enum a bug could still construct as
//! `Live` by mistake): a plain file on disk,
//! [`LiveSentinelPath::default_path`]'s default is `~/.memetrader/LIVE`.
//! [`crate::live_backend::LiveBackend::execute`] checks
//! [`LiveSentinelPath::exists`] fresh on every single call — the same
//! "check live, never cache" discipline `kill::FileKillSwitch` already
//! uses for the kill switch.
//!
//! This module never creates, writes, or deletes the file — turning
//! live sending on is the owner's own step, done outside this crate
//! (and outside this task, per its own instructions).

use std::path::{Path, PathBuf};

/// Env var override, same pattern `signer::SIGNER_SOCKET_ENV` and
/// `kill::KILL_PATH_ENV` already use — lets a test (or a future
/// multi-environment deployment) point this at a path other than the
/// real home-directory sentinel without this crate hardcoding one
/// true path.
pub const LIVE_SENTINEL_PATH_ENV: &str = "MEMETRADER_LIVE_SENTINEL_PATH";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSentinelPath(PathBuf);

impl LiveSentinelPath {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// [`LIVE_SENTINEL_PATH_ENV`] if set, else `~/.memetrader/LIVE`
    /// (`.` if `HOME` is not set — this crate still refuses safely, it
    /// just checks a relative path rather than failing to start).
    pub fn default_path() -> Self {
        if let Ok(from_env) = std::env::var(LIVE_SENTINEL_PATH_ENV) {
            if !from_env.trim().is_empty() {
                return Self(PathBuf::from(from_env));
            }
        }
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        Self(home.join(".memetrader").join("LIVE"))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Re-checked on every call — never cached on `self` or anywhere
    /// else, so a trip/clear of the real file takes effect on the very
    /// next order, not the next process restart.
    pub fn exists(&self) -> bool {
        self.0.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_path_does_not_exist() {
        let path = LiveSentinelPath::new("/this/path/should/not/exist/LIVE-sentinel-test");
        assert!(!path.exists());
    }

    #[test]
    fn re_checks_the_filesystem_on_every_call_not_a_cached_value() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel_path = dir.path().join("LIVE");
        let sentinel = LiveSentinelPath::new(&sentinel_path);
        assert!(!sentinel.exists());

        std::fs::write(&sentinel_path, b"").unwrap();
        assert!(sentinel.exists());

        std::fs::remove_file(&sentinel_path).unwrap();
        assert!(!sentinel.exists());
    }

    #[test]
    fn default_path_honors_the_env_override() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel_path = dir.path().join("LIVE");
        std::env::set_var(LIVE_SENTINEL_PATH_ENV, &sentinel_path);
        let sentinel = LiveSentinelPath::default_path();
        std::env::remove_var(LIVE_SENTINEL_PATH_ENV);
        assert_eq!(sentinel.path(), sentinel_path.as_path());
    }
}
