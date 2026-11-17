//! [`StrategyError`]: every way evaluating a strategy, scheduling it,
//! or converting a signal into an intent can fail.

use thiserror::Error;

pub type StrategyResult<T> = Result<T, StrategyError>;

#[derive(Debug, Error)]
pub enum StrategyError {
    #[error("strategy: invalid {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },

    #[error("strategy: sizing error: {0}")]
    Sizing(#[from] sizing::SizingError),

    #[error("strategy: positions error: {0}")]
    Positions(#[from] positions::PositionError),

    #[error("strategy: storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("strategy: serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

impl StrategyError {
    pub fn invalid(field: &'static str, reason: &'static str) -> Self {
        Self::Invalid { field, reason }
    }
}
