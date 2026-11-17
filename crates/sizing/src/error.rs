//! `SizingError`: every way this crate's own fraction math, Kelly
//! construction, or cap application can fail. A size shrunk to zero
//! by a cap, a correlation cut, or an under-sample Kelly edge is
//! never an error here — only a genuine invariant violation (bad
//! input, arithmetic overflow, a refused Kelly fraction, or an
//! upstream `types`/`portfolio` failure) is.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SizingError {
    #[error("invalid {field}: {reason}")]
    Invalid { field: &'static str, reason: String },

    #[error("arithmetic overflow computing {what}")]
    Overflow { what: &'static str },

    #[error(
        "configured kelly fraction {configured:.4} exceeds the allowed ceiling of {ceiling:.4}; full kelly is never applied directly"
    )]
    FullKellyRefused { configured: f64, ceiling: f64 },

    #[error("types error: {0}")]
    Types(#[from] types::TypesError),

    #[error("portfolio error: {0}")]
    Portfolio(#[from] portfolio::PortfolioError),
}

impl SizingError {
    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            reason: reason.into(),
        }
    }

    pub fn overflow(what: &'static str) -> Self {
        Self::Overflow { what }
    }
}

pub type SizingResult<T> = Result<T, SizingError>;
