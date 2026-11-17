//! `PositionError`: every way this crate's own book-keeping, mark-to-
//! market, or exit evaluation can fail. A risk flag or an exit signal
//! is never an error — only a genuine invariant violation (unknown
//! position, arithmetic overflow, a storage/rpc failure) is.

use thiserror::Error;

use types::PositionId;

#[derive(Debug, Error)]
pub enum PositionError {
    #[error("no open position found for id {0:?}")]
    NotFound(PositionId),

    #[error("position {0:?} is already closed")]
    AlreadyClosed(PositionId),

    #[error("a fill of zero size was rejected for position {0:?}")]
    ZeroSizeFill(PositionId),

    #[error("fill side {fill_side} does not match open position side {position_side} for {id:?}; use a reduce/close path instead")]
    SideMismatch {
        id: PositionId,
        fill_side: types::Side,
        position_side: types::Side,
    },

    #[error("fill size {fill_size} exceeds remaining open size {open_size} for position {id:?}")]
    OverFill {
        id: PositionId,
        fill_size: u64,
        open_size: u64,
    },

    #[error("arithmetic overflow computing {what}")]
    Overflow { what: &'static str },

    #[error("invalid {field}: {reason}")]
    Invalid { field: &'static str, reason: String },

    #[error("types error: {0}")]
    Types(#[from] types::TypesError),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("rpc error while marking a position: {0}")]
    Rpc(#[from] rpc::RpcError),
}

impl PositionError {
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

pub type PositionResult<T> = Result<T, PositionError>;
