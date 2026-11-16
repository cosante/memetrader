//! Conversion errors between generated proto messages and this crate's
//! Rust-side conversion targets. Never wraps a secret — every proto field
//! this crate's `convert_*` modules touch is public account/mint/slot
//! data, never a key, seed, or passphrase.

use thiserror::Error;

/// Something in a proto message did not round-trip cleanly into (or out
/// of) this crate's Rust-side form. Always carries a field name and a
/// non-secret reason — never a `Debug`/raw dump of the offending message.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConversionError {
    #[error("{field}: missing required field")]
    MissingField { field: &'static str },

    #[error("{field}: {reason}")]
    InvalidField { field: &'static str, reason: String },
}

impl ConversionError {
    pub fn missing(field: &'static str) -> Self {
        Self::MissingField { field }
    }

    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidField {
            field,
            reason: reason.into(),
        }
    }
}

impl From<ConversionError> for tonic::Status {
    fn from(err: ConversionError) -> Self {
        // `err.to_string()` only ever renders the field name plus the
        // non-secret `reason` text built by `invalid()`/`missing()`
        // above — never a `Debug` dump of a proto message — so nothing a
        // key or signature could leak through here.
        tonic::Status::invalid_argument(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_field_message_names_the_field() {
        let err = ConversionError::missing("event_id");
        assert_eq!(err.to_string(), "event_id: missing required field");
    }

    #[test]
    fn invalid_field_message_includes_reason() {
        let err = ConversionError::invalid("mint_pubkey", "not valid base58 pubkey");
        assert_eq!(err.to_string(), "mint_pubkey: not valid base58 pubkey");
    }

    #[test]
    fn converts_to_invalid_argument_status() {
        let status: tonic::Status = ConversionError::missing("bundle_id").into();
        assert_eq!(status.code(), tonic::Code::InvalidArgument);
        assert!(status.message().contains("bundle_id"));
    }
}
