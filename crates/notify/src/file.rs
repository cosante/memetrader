//! Always write a notice file under `data/notices/` — the local-file
//! channel is the one channel this crate guarantees, regardless of
//! owner policy or any filter: [`write_notice_file`] is called
//! unconditionally by every [`crate::Notifier`] in this crate before
//! any optional channel (currently only [`crate::email`]) is even
//! considered. Each notice is its own immutable file (named by
//! timestamp, kind, and id), never overwritten or appended to, so a
//! crash mid-write can never corrupt a previously written notice —
//! unlike `kill`'s single trip file, there is no "current state" to
//! protect here, only an append-only log.

use std::path::{Path, PathBuf};

use crate::error::{NotifyError, NotifyResult};
use crate::Notice;

/// Env var the owner's launcher may set to point every binary at the
/// same notices directory. Falls back to `data/notices` relative to
/// the process's current directory when unset or empty.
pub const NOTICE_DIR_ENV: &str = "MEMETRADER_NOTICE_DIR";

/// A resolved location for the notices directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeDir(PathBuf);

impl NoticeDir {
    /// Resolve from [`NOTICE_DIR_ENV`], falling back to `default_dir`.
    pub fn from_env_or(default_dir: impl AsRef<Path>) -> Self {
        let raw = std::env::var(NOTICE_DIR_ENV).ok();
        let path = match raw {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => default_dir.as_ref().to_path_buf(),
        };
        Self(path)
    }

    /// An explicit path, bypassing the env var — mainly for tests and
    /// for a caller that already resolved its own location.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl Default for NoticeDir {
    fn default() -> Self {
        Self::from_env_or("data/notices")
    }
}

/// One stable, collision-resistant filename per notice: the notice's
/// own timestamp and id are already unique, so two notices never
/// collide on disk even when written in the same millisecond.
fn file_name_for(notice: &Notice) -> String {
    format!(
        "{}-{}-{}.json",
        notice.created_at.format("%Y%m%dT%H%M%S%.3fZ"),
        notice.kind.label(),
        notice.id
    )
}

/// Write `notice` as pretty JSON under `dir`, creating `dir` (and any
/// missing parents) first. Returns the path actually written.
pub(crate) fn write_notice_file(dir: &Path, notice: &Notice) -> NotifyResult<PathBuf> {
    std::fs::create_dir_all(dir).map_err(|e| NotifyError::io(dir, e))?;

    let path = dir.join(file_name_for(notice));
    let json = serde_json::to_vec_pretty(notice)?;
    std::fs::write(&path, json).map_err(|e| NotifyError::io(&path, e))?;

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoticeKind;

    fn unique_temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-notify-file-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn writes_a_real_file_and_it_round_trips() {
        let dir = unique_temp_dir("roundtrip");
        let notice = Notice::new(NoticeKind::DailyReport, "t", "b");

        let path = write_notice_file(&dir, &notice).unwrap();
        assert!(path.exists());

        let bytes = std::fs::read(&path).unwrap();
        let decoded: Notice = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, notice);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_notices_in_the_same_dir_never_collide() {
        let dir = unique_temp_dir("nocollide");
        let a = Notice::new(NoticeKind::KillTrip, "a", "a");
        let b = Notice::new(NoticeKind::KillTrip, "b", "b");

        let path_a = write_notice_file(&dir, &a).unwrap();
        let path_b = write_notice_file(&dir, &b).unwrap();

        assert_ne!(path_a, path_b);
        assert!(path_a.exists());
        assert!(path_b.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notice_dir_env_var_overrides_default() {
        let dir = unique_temp_dir("env");
        std::env::set_var(NOTICE_DIR_ENV, &dir);
        let resolved = NoticeDir::from_env_or("data/notices");
        assert_eq!(resolved.as_path(), dir.as_path());
        std::env::remove_var(NOTICE_DIR_ENV);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
