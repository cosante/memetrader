//! Error type for the paper-trading engine.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PaperError {
    #[error("feed error: {0}")]
    Feed(String),
    #[error("insufficient cash: have {have} usd-micros, need {need} usd-micros")]
    InsufficientCash { have: i64, need: i64 },
    #[error("no open position to sell for mint {0}")]
    NoPosition(String),
    #[error("types error: {0}")]
    Types(#[from] types::TypesError),
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("invalid cost model parameter: {0}")]
    InvalidCostModel(String),
    #[error("invalid mint pubkey {0:?}: {1}")]
    InvalidMint(String, String),
}

pub type PaperResult<T> = Result<T, PaperError>;
