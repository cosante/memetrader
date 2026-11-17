//! [`AlphaError`]: every way building a feature, label, dataset, or
//! experiment in this crate can fail. No I/O error variant beyond
//! `Storage` — every other variant is a plain validation failure over
//! data the caller already holds in memory.

use thiserror::Error;

pub type AlphaResult<T> = Result<T, AlphaError>;

#[derive(Debug, Error)]
pub enum AlphaError {
    #[error("alpha: invalid {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },

    #[error("alpha: {left_len} scores and {right_len} labels must be the same length")]
    MismatchedLengths { left_len: usize, right_len: usize },

    #[error(
        "alpha: candidate '{name}' IC {ic:.4} is below the owner-set publish floor {floor:.4}"
    )]
    BelowPublishFloor { name: String, ic: f64, floor: f64 },

    #[error("alpha: storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("alpha: serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

impl AlphaError {
    pub fn invalid(field: &'static str, reason: &'static str) -> Self {
        Self::Invalid { field, reason }
    }
}
