//! [`LaunchError`]: every way building a launch/claim transaction, or
//! validating a [`crate::manifest::LaunchManifest`], can honestly fail.
//! "Honestly" matters here more than in most crates: a launch is the
//! single highest-stakes agent-operated action in this workspace (real
//! public money from strangers, not just the owner's own paper funds),
//! so every refusal below is a typed, named reason, never a panic and
//! never a silently-guessed success.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LaunchError {
    /// [`crate::manifest::LaunchManifest`] is missing a required
    /// disclosure field (team allocation, vesting, fee schedule, or the
    /// "not an investment" acknowledgement) — see
    /// `tests/manifest_required.rs`.
    #[error("launch manifest is missing required disclosure: {field}")]
    IncompleteDisclosure { field: &'static str },

    #[error("launch manifest is invalid: {field}: {reason}")]
    ManifestInvalid { field: &'static str, reason: String },

    /// `policy::Caps::max_launches_per_day` (owner-set, default 0) would
    /// be exceeded — see `tests/cap_zero.rs`. Agents cannot raise this
    /// cap; this crate only ever reads it.
    #[error(
        "launch cap exceeded: {launches_today} launch(es) already today, cap is \
         {max_launches_per_day}/day"
    )]
    CapExceeded {
        launches_today: u32,
        max_launches_per_day: u32,
    },

    /// This pad/operation is a real, documented gap in `ix` itself (no
    /// independently-verified on-chain layout yet) — never a guessed
    /// byte layout. Mirrors `ix::error::IxError::VenueUnsupported`'s own
    /// convention.
    #[error("{pad} does not support {operation} yet: {reason}")]
    VenueUnsupported {
        pad: &'static str,
        operation: &'static str,
        reason: &'static str,
    },

    #[error("instruction build failed: {0}")]
    Ix(#[from] ix::IxError),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("comparison data error: {0}")]
    CompareData(String),
}

pub type LaunchResult<T> = Result<T, LaunchError>;
