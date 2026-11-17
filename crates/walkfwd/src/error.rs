//! [`WalkForwardError`]: the one way building a [`crate::WalkForward`]
//! spec can fail. No I/O, no network — every variant is a plain
//! parameter-validation failure.

use thiserror::Error;

pub type WalkForwardResult<T> = Result<T, WalkForwardError>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WalkForwardError {
    #[error("walk-forward {field} must be non-zero")]
    ZeroParameter { field: &'static str },
}

impl WalkForwardError {
    pub fn zero(field: &'static str) -> Self {
        Self::ZeroParameter { field }
    }
}
