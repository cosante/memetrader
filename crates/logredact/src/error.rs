//! Errors for the `logredact` crate.

use thiserror::Error;

/// Errors that can occur while building or installing the redacting
/// tracing layer. Nothing in this crate can fail by *leaking* a secret —
/// these are purely plumbing/config errors.
#[derive(Debug, Error)]
pub enum RedactError {
    #[error("invalid redaction pattern: {0}")]
    InvalidPattern(String),

    #[error("failed to install the redacting tracing subscriber: {0}")]
    InstallFailed(String),
}

/// Result alias for this crate's fallible operations.
pub type RedactResult<T> = Result<T, RedactError>;
