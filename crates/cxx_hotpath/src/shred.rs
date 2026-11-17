//! [`ShredParser`]: parses this crate's own small, explicitly-defined
//! shred/geyser frame wire format (see `cpp/shred_decode.h` for the
//! exact byte layout and the documented reason it is not literally
//! Solana's turbine/geyser wire format).

use crate::error::{HotpathError, HotpathResult};

/// One parsed frame: a fixed `slot`/`index`/`kind` header plus a
/// variable-length `payload`. `payload` is `bytes::Bytes` so a caller
/// that keeps many frames around is not forced to copy each one's
/// payload again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShredFrame {
    pub slot: u64,
    pub index: u32,
    pub kind: u8,
    pub payload: bytes::Bytes,
}

/// Something that can parse a raw frame buffer into a [`ShredFrame`].
pub trait ShredParser {
    fn parse(&self, raw: &[u8]) -> HotpathResult<ShredFrame>;
}

/// The real [`ShredParser`] implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct CxxShredParser;

impl ShredParser for CxxShredParser {
    fn parse(&self, raw: &[u8]) -> HotpathResult<ShredFrame> {
        if raw.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        self.dispatch_parse(raw)
    }
}

#[cfg(feature = "native")]
impl CxxShredParser {
    fn dispatch_parse(&self, raw: &[u8]) -> HotpathResult<ShredFrame> {
        let outcome = crate::bridge::ffi::hotpath_parse_frame(raw);
        if outcome.ok {
            Ok(ShredFrame {
                slot: outcome.slot,
                index: outcome.index,
                kind: outcome.kind,
                payload: bytes::Bytes::from(outcome.payload),
            })
        } else {
            tracing::debug!(error = %outcome.error, "cxx_hotpath: frame parse failed");
            Err(HotpathError::InvalidFrame(outcome.error))
        }
    }
}

/// Without the `native` feature, frame parsing has no real
/// implementation to run — this crate deliberately does not keep a
/// second, pure-Rust frame parser (unlike [`crate::batch::scalar_batch`]
/// for tick batching), since the whole point of this type is to be the
/// optional fast path over a format C++ owns; a non-optional parser
/// for the same wire format belongs in a different, always-built
/// crate if one is ever needed.
#[cfg(not(feature = "native"))]
impl CxxShredParser {
    fn dispatch_parse(&self, _raw: &[u8]) -> HotpathResult<ShredFrame> {
        Err(HotpathError::NotCompiled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_buffer_is_refused_before_any_dispatch() {
        let parser = CxxShredParser;
        let err = parser.parse(&[]).unwrap_err();
        assert!(matches!(err, HotpathError::EmptyInput));
    }

    /// A real encode-then-parse round trip through the actual C++
    /// parser, per the wire format documented in
    /// `cpp/shred_decode.h`: 8-byte LE slot, 4-byte LE index, 1-byte
    /// kind, then payload.
    #[cfg(feature = "native")]
    #[test]
    fn a_real_hand_encoded_frame_parses_back_to_the_same_fields() {
        let slot: u64 = 123_456_789;
        let index: u32 = 42;
        let kind: u8 = 1; // "code" shred
        let payload: &[u8] = b"not-a-key-just-shred-payload-bytes";

        let mut raw = Vec::new();
        raw.extend_from_slice(&slot.to_le_bytes());
        raw.extend_from_slice(&index.to_le_bytes());
        raw.push(kind);
        raw.extend_from_slice(payload);

        let parser = CxxShredParser;
        let frame = parser.parse(&raw).expect("real parse should succeed");
        assert_eq!(frame.slot, slot);
        assert_eq!(frame.index, index);
        assert_eq!(frame.kind, kind);
        assert_eq!(frame.payload.as_ref(), payload);
    }

    #[cfg(feature = "native")]
    #[test]
    fn an_unknown_kind_byte_is_rejected_with_a_typed_error() {
        let mut raw = vec![0u8; 13];
        raw[12] = 9; // not 0 (data) or 1 (code)
        let parser = CxxShredParser;
        let err = parser.parse(&raw).unwrap_err();
        assert!(matches!(err, HotpathError::InvalidFrame(_)));
    }

    #[cfg(not(feature = "native"))]
    #[test]
    fn without_native_a_non_empty_buffer_reports_not_compiled() {
        let parser = CxxShredParser;
        assert!(matches!(
            parser.parse(&[0u8; 32]),
            Err(HotpathError::NotCompiled)
        ));
    }
}
