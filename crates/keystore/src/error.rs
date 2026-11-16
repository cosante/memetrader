//! Errors for the `keystore` crate.

use std::path::PathBuf;
use thiserror::Error;

/// Errors from creating, loading, or unlocking a keystore. None of these
/// variants ever carry a passphrase or secret key byte — only paths,
/// ids, and OS-level details.
#[derive(Debug, Error)]
pub enum KeystoreError {
    #[error("keystore path {0:?} is readable or writable by someone other than its owner; refusing to use it")]
    InsecurePermissions(PathBuf),

    #[error("refusing an empty passphrase")]
    EmptyPassphrase,

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("keystore file is corrupt or not valid JSON: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("wrong passphrase or corrupted keystore")]
    DecryptionFailed,

    #[error("no key with id {0:?} in this store")]
    UnknownKeyId(String),

    #[error("a keystore already exists at {0:?}; refusing to overwrite it")]
    AlreadyExists(PathBuf),

    #[error("no keystore found at {0:?}; create one first")]
    NotFound(PathBuf),

    #[error("local peer (uid {0}) is not authorized to open this keystore's session")]
    AclDenied(u32),
}

/// Result alias for this crate's fallible operations.
pub type KeystoreResult<T> = Result<T, KeystoreError>;
