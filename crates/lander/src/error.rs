//! [`LandError`]: every failure mode this crate's own code can surface.
//!
//! A bad trade outcome that this crate itself *detected and reported
//! honestly* (kill tripped, policy capped, simulation said no, every
//! send path failed) is **not** a `LandError` — it is a normal
//! [`crate::LandOutcome`] variant inside an `Ok(LandResult)`. `LandError`
//! is reserved for this crate failing to even produce that report (a
//! lower-level crate returned an error it cannot recover from, a
//! malformed request, a programming bug this crate can at least turn
//! into a typed error instead of a panic).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LandError {
    #[error("kill-switch error: {0}")]
    Kill(#[from] kill::KillError),

    #[error("policy error: {0}")]
    Policy(#[from] policy::PolicyError),

    #[error("signer error: {0}")]
    Signer(#[from] signer::SignerError),

    #[error("rpc error: {0}")]
    Rpc(#[from] rpc::RpcError),

    #[error("simulation error: {0}")]
    Sim(#[from] simulate::SimError),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("proto conversion error: {0}")]
    Proto(#[from] proto::ConversionError),

    #[error("http error talking to {what}: {detail}")]
    Http { what: &'static str, detail: String },

    #[error("could not parse {what}'s response: {detail}")]
    ResponseParse { what: &'static str, detail: String },

    #[error("invalid land request: {field}: {reason}")]
    InvalidRequest { field: &'static str, reason: String },

    #[error("retry attempted with a different idempotency key than the original attempt (had {original:?}, got {retried:?}) — refusing, a retry must replay the exact same request")]
    IdempotencyKeyMismatch { original: String, retried: String },

    #[error("encode error: {0}")]
    Encode(String),
}

/// Result alias for this crate's own fallible operations. Distinct from
/// [`crate::LandResult`], which is the *value* this crate returns inside
/// an `Ok(..)` describing how a land attempt actually went.
pub type LanderResult<T> = Result<T, LandError>;
