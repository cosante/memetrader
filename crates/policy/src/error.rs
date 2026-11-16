//! Errors for the `policy` crate: parse failures, and a missing
//! non-negotiable (right now, only `kill_switch_path` — see
//! `Policy::validate`). Never wraps anything secret; this crate never
//! reads a key in the first place.

use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("io error reading policy file at {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse policy toml: {0}")]
    Parse(String),

    /// A required non-negotiable (right now: `kill_switch_path`) is
    /// missing or empty. Everything else in [`crate::Policy`] is a
    /// permissive owner setting with a sane built-in default — this is
    /// the one thing this crate refuses to silently default.
    #[error("policy is missing a non-negotiable: {0}")]
    MissingNonNegotiable(&'static str),

    #[error("failed to watch policy file for changes: {0}")]
    Watch(String),
}

impl PolicyError {
    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().to_path_buf(),
            source,
        }
    }
}

/// Result alias for this crate's fallible operations.
pub type PolicyResult<T> = Result<T, PolicyError>;
