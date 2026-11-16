//! Parse and invariant failures shared across the `types` crate.
//!
//! This crate performs no I/O, so [`TypesError`] only ever reports problems
//! found while constructing, parsing, or validating a value already held in
//! memory (bad enum tag, overflow, malformed id, ...).

use thiserror::Error;

/// Errors raised while constructing or validating a `types` value.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TypesError {
    #[error("unknown {kind} variant: {value:?}")]
    UnknownVariant { kind: &'static str, value: String },

    #[error("invalid {field}: {reason}")]
    Invalid { field: &'static str, reason: String },

    #[error("arithmetic overflow computing {what}")]
    Overflow { what: &'static str },

    #[error("empty or malformed id for {kind}")]
    MalformedId { kind: &'static str },
}

impl TypesError {
    pub fn unknown_variant(kind: &'static str, value: impl Into<String>) -> Self {
        Self::UnknownVariant {
            kind,
            value: value.into(),
        }
    }

    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            field,
            reason: reason.into(),
        }
    }

    pub fn overflow(what: &'static str) -> Self {
        Self::Overflow { what }
    }

    pub fn malformed_id(kind: &'static str) -> Self {
        Self::MalformedId { kind }
    }
}

pub type TypesResult<T> = Result<T, TypesError>;
