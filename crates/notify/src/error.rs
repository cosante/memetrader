//! [`NotifyError`]: every way writing or sending a notice can honestly
//! fail. Never carries a key or passphrase — nothing in this crate's
//! data model has a secret-shaped field to begin with.

use std::path::Path;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum NotifyError {
    #[error("io error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("could not serialize notice: {0}")]
    Serde(#[from] serde_json::Error),
}

impl NotifyError {
    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            source,
        }
    }
}

pub type NotifyResult<T> = Result<T, NotifyError>;
