//! [`PromoteError`]: every way considering, promoting, or rolling back a
//! candidate can fail.

use thiserror::Error;

pub type PromoteResult<T> = Result<T, PromoteError>;

#[derive(Debug, Error)]
pub enum PromoteError {
    #[error("promote: storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("promote: strategy error: {0}")]
    Strategy(#[from] strategy::StrategyError),

    #[error("promote: agents_runtime error: {0}")]
    Agents(#[from] agents_runtime::AgentError),

    #[error("promote: types error: {0}")]
    Types(#[from] types::TypesError),

    #[error("promote: serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}
