//! Errors for the `signer` crate. None of these variants ever carry a
//! key byte or passphrase — only ids, program labels, and wrapped
//! lower-level errors that already uphold that same guarantee
//! (`keystore::KeystoreError`, `kill::KillError`).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SignerError {
    /// The kill switch is tripped. The one hard refusal in this crate.
    #[error("kill switch is tripped; refusing to sign")]
    Killed,

    /// A `SignRequest` referenced a program id outside the allowlist.
    #[error("program {0:?} is not in this signer's allowlist")]
    UnauthorizedProgram(String),

    /// A `SignRequest` named a key id this process's unlocked session
    /// does not hold.
    #[error("no key with id {0:?} in this signer's unlocked session")]
    UnknownKey(String),

    /// Keypair bytes read back out of an `UnlockedKey` did not parse as
    /// a valid keypair. Should be unreachable in practice —
    /// `keystore` only ever stores bytes it itself generated — kept as
    /// a typed error instead of a panic so a corrupted store fails a
    /// `SignRequest`, not the whole process.
    #[error("stored key material for {0:?} is malformed")]
    MalformedKey(String),

    #[error("keystore error: {0}")]
    Keystore(#[from] keystore::KeystoreError),

    #[error("kill-switch error: {0}")]
    Kill(#[from] kill::KillError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("protocol error: {0}")]
    Protocol(String),
}

/// Result alias for this crate's fallible operations.
pub type SignerResult<T> = Result<T, SignerError>;
