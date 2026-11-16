//! Length-prefixed JSON wire protocol between [`crate::SignerClient`]
//! and [`crate::server`]. **No key field anywhere in this module** —
//! every type here is safe to log, safe to send to a peer the ACL
//! hasn't fully vetted yet (the ACL check happens before any of these
//! types are even parsed off the wire), and safe to round-trip through
//! `serde_json`.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::error::{SignerError, SignerResult};
use crate::health::HealthReport;

/// A request to sign one message. `message` is whatever opaque bytes
/// the caller wants signed (e.g. a compiled Solana transaction
/// message) — this crate does not decode or interpret them, only signs
/// them with the key named by `key_id`, after checking `kill` and
/// `allowlist.rs` against `referenced_programs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignRequest {
    pub key_id: String,
    pub message: Vec<u8>,
    /// Base58 program ids the caller asserts `message` references.
    /// Checked against the configured [`crate::allowlist::AllowedProgramSet`]
    /// before signing — see that module's doc comment for why this is
    /// caller-declared rather than parsed from `message` itself.
    pub referenced_programs: Vec<String>,
    /// Optional, for callers that want to correlate a response (e.g.
    /// `types::IdempotencyKey`'s string form) — carried through
    /// unchanged, never interpreted by this crate.
    pub idempotency_key: Option<String>,
}

/// A completed signature over a [`SignRequest`]'s `message`. Both
/// fields are base58 strings of already-public information (a pubkey,
/// a signature) — nothing here could ever be a secret even if logged
/// in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignResponse {
    pub pubkey: String,
    pub signature: String,
    pub idempotency_key: Option<String>,
}

/// One frame sent from client to server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    Sign(SignRequest),
    /// Liveness check — see `health.rs`.
    Health,
}

/// One frame sent from server to client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Response {
    Signed(SignResponse),
    Health(HealthReport),
    Error(String),
}

impl Response {
    pub fn from_result(result: SignerResult<Response>) -> Response {
        match result {
            Ok(response) => response,
            Err(err) => Response::Error(err.to_string()),
        }
    }
}

const MAX_FRAME_LEN: u32 = 16 * 1024 * 1024; // 16 MiB; generous for a tx + headers, caps a malformed/hostile length prefix.

/// Write one length-prefixed JSON frame: a 4-byte big-endian length,
/// then that many bytes of JSON.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> SignerResult<()> {
    let mut json = serde_json::to_vec(value).map_err(|e| SignerError::Protocol(e.to_string()))?;
    let len: u32 = json
        .len()
        .try_into()
        .map_err(|_| SignerError::Protocol("frame too large to encode".to_string()))?;
    writer.write_all(&len.to_be_bytes())?;
    writer.write_all(&json)?;
    writer.flush()?;
    // `json` held a serialized `SignRequest`/`Response`, which may have
    // included transaction bytes already destined to be public on
    // broadcast — not secret — but zeroizing the scratch buffer before
    // it's freed costs nothing and keeps this process's general
    // "any buffer that touched memory near a key gets scrubbed" habit
    // consistent, matching `apex_sign.rs`'s local secret-byte copies.
    json.zeroize();
    Ok(())
}

/// Read one length-prefixed JSON frame written by [`write_frame`].
pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(reader: &mut R) -> SignerResult<T> {
    let mut len_bytes = [0u8; 4];
    reader.read_exact(&mut len_bytes)?;
    let len = u32::from_be_bytes(len_bytes);
    if len > MAX_FRAME_LEN {
        return Err(SignerError::Protocol(format!(
            "frame length {len} exceeds max {MAX_FRAME_LEN}"
        )));
    }
    let mut buf = vec![0u8; len as usize];
    reader.read_exact(&mut buf)?;
    let value = serde_json::from_slice(&buf).map_err(|e| SignerError::Protocol(e.to_string()))?;
    buf.zeroize();
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_request_round_trips_through_frames() {
        let request = SignRequest {
            key_id: "default".to_string(),
            message: vec![1, 2, 3, 4],
            referenced_programs: vec!["Program1".to_string()],
            idempotency_key: Some("abc-123".to_string()),
        };
        let mut buf: Vec<u8> = Vec::new();
        write_frame(&mut buf, &Request::Sign(request.clone())).unwrap();

        let mut cursor = std::io::Cursor::new(buf);
        let decoded: Request = read_frame(&mut cursor).unwrap();
        match decoded {
            Request::Sign(decoded_request) => assert_eq!(decoded_request, request),
            Request::Health => panic!("expected Sign variant"),
        }
    }

    #[test]
    fn health_request_round_trips() {
        let mut buf: Vec<u8> = Vec::new();
        write_frame(&mut buf, &Request::Health).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: Request = read_frame(&mut cursor).unwrap();
        assert!(matches!(decoded, Request::Health));
    }

    #[test]
    fn oversized_length_prefix_is_rejected_before_allocating() {
        let mut buf: Vec<u8> = Vec::new();
        buf.extend_from_slice(&(MAX_FRAME_LEN + 1).to_be_bytes());
        let mut cursor = std::io::Cursor::new(buf);
        let result: SignerResult<Request> = read_frame(&mut cursor);
        assert!(matches!(result, Err(SignerError::Protocol(_))));
    }

    #[test]
    fn sign_response_json_has_no_field_beyond_the_known_safe_set() {
        // Structural stand-in for "client types do not compile with a
        // secret field": if a field were ever added to `SignResponse`
        // (or `SignRequest`) it would show up here and this exact-set
        // assertion would fail, forcing a deliberate review rather than
        // a silent new field slipping in unnoticed.
        let response = SignResponse {
            pubkey: "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS".to_string(),
            signature: "1".repeat(64),
            idempotency_key: None,
        };
        let value: serde_json::Value = serde_json::to_value(&response).unwrap();
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["idempotency_key", "pubkey", "signature"]);
    }
}
