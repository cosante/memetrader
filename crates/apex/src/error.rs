//! `ApexError`: every failure mode this crate can surface. No variant
//! carries a key, passphrase, or API secret — the same guarantee
//! `signer::SignerError`/`venues::VenueError` already uphold.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApexError {
    #[error(transparent)]
    Venue(#[from] venues::VenueError),

    #[error(transparent)]
    Signer(#[from] signer::SignerError),

    #[error(transparent)]
    Policy(#[from] policy::PolicyError),

    #[error(transparent)]
    Kill(#[from] kill::KillError),

    #[error(transparent)]
    Storage(#[from] storage::StorageError),

    #[error(transparent)]
    Types(#[from] types::TypesError),

    /// The kill switch is tripped; this crate refuses to even attempt
    /// a live order. Checked locally in `orders.rs` *before* a signed
    /// request is ever built, in addition to `signer`'s own check —
    /// defense in depth, matching `kill`'s own module doc ("every
    /// sender in this workspace must check immediately before signing
    /// or broadcasting anything").
    #[error("kill switch is tripped; refusing to submit a live order")]
    Killed,

    /// A `policy::Caps`/`policy::Budget` line would be exceeded by this
    /// order. Carries the specific line name, not a key or amount that
    /// could be mistaken for anything secret.
    #[error("policy line {0:?} would be exceeded by this order")]
    CapExceeded(&'static str),

    /// The same `client_order_id` was already claimed by an earlier
    /// call — see `storage::Store::claim_idempotency_key`. Never a
    /// silent duplicate-submit.
    #[error("order {0:?} was already submitted (idempotency key already claimed)")]
    DuplicateOrder(String),

    /// `ApexCredentials::from_env` could not find a usable
    /// `APEX_API_KEY`/`APEX_API_SECRET` pair. Never logs which one was
    /// missing beyond the env var name itself.
    #[error("apex credentials error: {0}")]
    Credentials(String),

    #[error("unknown apex instrument: {0:?}")]
    UnknownInstrument(String),

    #[error("invalid apex order: {0}")]
    InvalidOrder(String),
}

pub type ApexResult<T> = Result<T, ApexError>;
