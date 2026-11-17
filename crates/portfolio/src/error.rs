//! `PortfolioError`: every way this crate's own aggregation,
//! persistence, or target-allocation validation can fail. A negative
//! drawdown, a wide spread, or a position the owner has not sized yet
//! is never an error here — only a genuine invariant violation
//! (arithmetic overflow, an unreadable snapshot, a storage/rpc/
//! upstream `positions` failure) is.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PortfolioError {
    #[error("arithmetic overflow computing {what}")]
    Overflow { what: &'static str },

    #[error("invalid {field}: {reason}")]
    Invalid { field: &'static str, reason: String },

    #[error("no equity history recorded yet")]
    NoHistory,

    #[error("snapshot row {id} could not be decoded as a portfolio snapshot: {reason}")]
    BadSnapshot { id: String, reason: String },

    #[error("types error: {0}")]
    Types(#[from] types::TypesError),

    #[error("positions error: {0}")]
    Positions(#[from] positions::PositionError),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("rpc error while stamping a portfolio snapshot: {0}")]
    Rpc(#[from] rpc::RpcError),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl PortfolioError {
    pub fn overflow(what: &'static str) -> Self {
        Self::Overflow { what }
    }

    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            reason: reason.into(),
        }
    }
}

pub type PortfolioResult<T> = Result<T, PortfolioError>;
