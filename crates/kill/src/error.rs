//! Errors for the `kill` crate.

use std::path::{Path, PathBuf};
use thiserror::Error;

/// Errors from reading, writing, or encoding kill-switch state. None of
/// these variants ever carries a key or passphrase — only paths, OS
/// errors, and encode/decode failures of a plain JSON trip record.
#[derive(Debug, Error)]
pub enum KillError {
    #[error("io error touching kill file at {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to encode or decode kill state: {0}")]
    Encode(String),
}

impl KillError {
    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().to_path_buf(),
            source,
        }
    }
}

/// Result alias for this crate's fallible operations.
pub type KillResult<T> = Result<T, KillError>;
