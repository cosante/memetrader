//! Resolve and validate the on-disk location of a keystore file.

use crate::error::{KeystoreError, KeystoreResult};
use std::path::{Path, PathBuf};

/// A validated location for an encrypted keystore file on disk.
///
/// Validation is deliberately paranoid about an *existing* file at the
/// path: if it is readable or writable by anyone other than its owner,
/// construction refuses outright rather than trusting the caller to
/// check later. A path with nothing on disk yet is accepted — `store.rs`
/// creates the file with `0600` permissions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeystorePath(PathBuf);

/// Env var the owner's launcher sets to point at the real keystore file.
pub const KEYSTORE_PATH_ENV: &str = "KEYSTORE_PATH";

impl KeystorePath {
    /// Resolve from the `KEYSTORE_PATH` env var, falling back to
    /// `default_path` if it is unset or empty.
    pub fn from_env_or(default_path: impl AsRef<Path>) -> KeystoreResult<Self> {
        let raw = std::env::var(KEYSTORE_PATH_ENV).ok();
        let path = match raw {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => default_path.as_ref().to_path_buf(),
        };
        Self::new(path)
    }

    /// Validate an explicit path.
    pub fn new(path: impl Into<PathBuf>) -> KeystoreResult<Self> {
        let path = path.into();
        reject_insecure_existing_permissions(&path)?;
        Ok(Self(path))
    }

    /// The validated filesystem path.
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

#[cfg(unix)]
fn reject_insecure_existing_permissions(path: &Path) -> KeystoreResult<()> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mode = meta.permissions().mode();
            // Any group or other bit (read, write, or execute) set is
            // too permissive for a file holding an encrypted keystore.
            if mode & 0o077 != 0 {
                return Err(KeystoreError::InsecurePermissions(path.to_path_buf()));
            }
            Ok(())
        }
        // Nothing on disk yet — nothing to reject. `store.rs` is
        // responsible for creating it with safe permissions.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(KeystoreError::Io(e)),
    }
}

#[cfg(not(unix))]
fn reject_insecure_existing_permissions(_path: &Path) -> KeystoreResult<()> {
    // Only Unix-style mode bits are checked; this crate targets Linux and
    // macOS owner boxes (see hosting-all-on-oracle memory note).
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-keystore-paths-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn accepts_nonexistent_path() {
        let p = unique_temp_path("nonexistent");
        assert!(KeystorePath::new(&p).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_world_readable_existing_file() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let p = unique_temp_path("world-readable");
        {
            let mut f = std::fs::File::create(&p).expect("create temp file");
            f.write_all(b"not a real keystore")
                .expect("write temp file");
        }
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644))
            .expect("chmod temp file");

        let result = KeystorePath::new(&p);
        let _ = std::fs::remove_file(&p);
        assert!(matches!(result, Err(KeystoreError::InsecurePermissions(_))));
    }

    #[cfg(unix)]
    #[test]
    fn accepts_owner_only_existing_file() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let p = unique_temp_path("owner-only");
        {
            let mut f = std::fs::File::create(&p).expect("create temp file");
            f.write_all(b"not a real keystore")
                .expect("write temp file");
        }
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))
            .expect("chmod temp file");

        let result = KeystorePath::new(&p);
        let _ = std::fs::remove_file(&p);
        assert!(result.is_ok());
    }
}
