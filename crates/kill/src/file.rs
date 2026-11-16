//! `data/KILL` trip file: its presence on disk, not any in-memory flag,
//! is the single source of truth for "is the switch tripped". Every
//! process that constructs a [`crate::FileKillSwitch`] against the same
//! path reads the same answer, immediately, including right after a
//! crash or a fresh restart.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{KillError, KillResult};
use crate::Trip;

/// Env var the owner's launcher may set to point every binary at the
/// same trip-file location. Falls back to `data/KILL` relative to the
/// process's current directory when unset or empty.
pub const KILL_PATH_ENV: &str = "MEMETRADER_KILL_PATH";

/// A resolved location for the kill trip file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillFilePath(PathBuf);

impl KillFilePath {
    /// Resolve from [`KILL_PATH_ENV`], falling back to `default_path`.
    pub fn from_env_or(default_path: impl AsRef<Path>) -> Self {
        let raw = std::env::var(KILL_PATH_ENV).ok();
        let path = match raw {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => default_path.as_ref().to_path_buf(),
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

const FORMAT_VERSION: u8 = 1;

#[derive(Serialize, Deserialize)]
struct TripFile {
    version: u8,
    trip: Trip,
}

/// `Ok(None)` means the switch is not tripped: nothing exists at `path`.
pub(crate) fn read_trip(path: &Path) -> KillResult<Option<Trip>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let file: TripFile =
                serde_json::from_slice(&bytes).map_err(|e| KillError::Encode(e.to_string()))?;
            Ok(Some(file.trip))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(KillError::io(path, e)),
    }
}

/// Write the trip file atomically: a sibling temp file is written and
/// `fsync`'d, then `rename`'d over `path`. `rename` within the same
/// directory is atomic on POSIX filesystems, so a crash before the
/// rename leaves whatever was already at `path` (tripped or not)
/// untouched, and a crash after leaves the fully-written new trip.
pub(crate) fn write_trip(path: &Path, trip: &Trip) -> KillResult<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir).map_err(|e| KillError::io(dir, e))?;
    }
    let dir = dir.unwrap_or_else(|| Path::new("."));

    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("KILL");
    let tmp_path = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));

    let file = TripFile {
        version: FORMAT_VERSION,
        trip: trip.clone(),
    };
    let json = serde_json::to_vec_pretty(&file).map_err(|e| KillError::Encode(e.to_string()))?;

    {
        let mut tmp = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| KillError::io(&tmp_path, e))?;
        tmp.write_all(&json)
            .map_err(|e| KillError::io(&tmp_path, e))?;
        tmp.sync_all().map_err(|e| KillError::io(&tmp_path, e))?;
    }

    let rename_result = std::fs::rename(&tmp_path, path);
    if rename_result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    rename_result.map_err(|e| KillError::io(path, e))
}

/// Remove the trip file, clearing the switch. Only ever called from
/// [`crate::FileKillSwitch::untrip`], which only exists when this crate
/// is compiled with the `owner-unkill` feature — see that feature's
/// doc comment and `tests/agents_cannot_unkill.rs`.
#[cfg(feature = "owner-unkill")]
pub(crate) fn remove_trip(path: &Path) -> KillResult<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(KillError::io(path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KillReason;

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-kill-file-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn missing_file_reads_as_not_tripped() {
        let path = unique_temp_path("missing");
        assert!(read_trip(&path).unwrap().is_none());
    }

    #[test]
    fn write_then_read_round_trips() {
        let path = unique_temp_path("roundtrip");
        let trip = Trip::now(KillReason::OwnerManual {
            note: Some("test".into()),
        });
        write_trip(&path, &trip).unwrap();

        let read_back = read_trip(&path).unwrap().expect("trip file exists");
        assert_eq!(read_back.reason, trip.reason);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn write_creates_parent_directories() {
        let dir = unique_temp_path("nested-dir");
        let path = dir.join("KILL");
        let trip = Trip::now(KillReason::PolicyBreach {
            detail: "cap exceeded".into(),
        });
        write_trip(&path, &trip).unwrap();
        assert!(path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
