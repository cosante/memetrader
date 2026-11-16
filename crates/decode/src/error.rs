//! `DecodeError`: every failure mode this crate can produce. Every public
//! decode function returns `DecodeResult<T>` — none of them panic on
//! malformed or truncated input (`tests/unknown_program.rs` and this
//! crate's own fixture tests exercise that directly).

use thiserror::Error;

/// Every way a decode can fail. Deliberately never carries secret bytes —
/// only field names, lengths, and short diagnostic strings, so this is safe
/// to log through `logredact` or return to a caller unchanged.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// No [`crate::Decoder`] is registered for this program id — either a
    /// genuinely unknown program, or one `ids.rs` has not been taught yet.
    #[error("unknown program id: {0}")]
    UnknownProgram(String),

    /// Fewer bytes than the layout needs, anywhere — truncated account,
    /// truncated log payload, truncated instruction data.
    #[error("{what}: need at least {need} bytes, got {got}")]
    ShortBuffer {
        what: &'static str,
        need: usize,
        got: usize,
    },

    /// The leading 8-byte Anchor discriminator did not match any
    /// discriminator this decoder knows for this account/event/instruction
    /// family — most often means the bytes belong to a different account
    /// type than the caller thought, or an IDL has drifted since this
    /// crate's layouts were last refreshed (see `README.md`).
    #[error("{what}: discriminator mismatch, got {got:?}")]
    DiscriminatorMismatch { what: &'static str, got: [u8; 8] },

    /// A `pubkey`-typed field did not contain 32 valid bytes.
    #[error("{field}: invalid pubkey")]
    InvalidPubkey { field: &'static str },

    /// A borsh `string` field was not valid UTF-8.
    #[error("{field}: invalid utf-8")]
    InvalidUtf8 { field: &'static str },

    /// A field decoded to a value this crate's enum does not have a variant
    /// for (for example an unrecognized `pool_type`/`curve_type` tag byte).
    #[error("{field}: unrecognized tag {tag}")]
    UnrecognizedTag { field: &'static str, tag: u8 },

    /// A real, known program/account/instruction whose exact byte layout
    /// this crate deliberately does not attempt to decode yet (documented
    /// at each call site — never a silent `todo!()`). Typed, not a panic.
    #[error("not decoded yet: {0}")]
    UnsupportedVariant(String),
}

pub type DecodeResult<T> = Result<T, DecodeError>;

impl DecodeError {
    pub fn short(what: &'static str, need: usize, got: usize) -> Self {
        Self::ShortBuffer { what, need, got }
    }
}

/// Lets a future gRPC-facing crate (see `proto::ConversionError`'s own
/// `tonic::Status` bridge) report a decode failure the same way the rest of
/// this workspace reports a conversion failure, without `decode` itself
/// depending on `tonic`.
impl From<DecodeError> for proto::ConversionError {
    fn from(err: DecodeError) -> Self {
        match err {
            DecodeError::UnknownProgram(id) => {
                proto::ConversionError::invalid("program_id", format!("unknown program: {id}"))
            }
            DecodeError::ShortBuffer { what, need, got } => proto::ConversionError::invalid(
                "data",
                format!("{what}: need at least {need} bytes, got {got}"),
            ),
            DecodeError::DiscriminatorMismatch { what, got } => {
                proto::ConversionError::invalid("data", format!("{what}: discriminator {got:?}"))
            }
            DecodeError::InvalidPubkey { field } => {
                proto::ConversionError::invalid(field, "invalid pubkey")
            }
            DecodeError::InvalidUtf8 { field } => {
                proto::ConversionError::invalid(field, "invalid utf-8")
            }
            DecodeError::UnrecognizedTag { field, tag } => {
                proto::ConversionError::invalid(field, format!("unrecognized tag {tag}"))
            }
            DecodeError::UnsupportedVariant(reason) => {
                proto::ConversionError::invalid("data", reason)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_buffer_formats_its_message_without_panicking() {
        let err = DecodeError::short("bonding curve", 41, 10);
        assert_eq!(
            err.to_string(),
            "bonding curve: need at least 41 bytes, got 10"
        );
    }

    #[test]
    fn every_variant_converts_to_a_proto_conversion_error() {
        let variants = vec![
            DecodeError::UnknownProgram("X".to_string()),
            DecodeError::short("acct", 8, 1),
            DecodeError::DiscriminatorMismatch {
                what: "acct",
                got: [0; 8],
            },
            DecodeError::InvalidPubkey { field: "mint" },
            DecodeError::InvalidUtf8 { field: "name" },
            DecodeError::UnrecognizedTag {
                field: "pool_type",
                tag: 9,
            },
            DecodeError::UnsupportedVariant("clmm".to_string()),
        ];
        for v in variants {
            let _: proto::ConversionError = v.into();
        }
    }
}
