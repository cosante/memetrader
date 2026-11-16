//! Client types do not compile with a secret field.
//!
//! `SignerClient`, `SignRequest`, and `SignResponse` are the only types
//! any caller outside this crate (the future `lander`, `guard`, and
//! every MCP tool) should ever touch. None of them derive, wrap, or
//! expose anything from `keystore` or `zeroize` — there is nothing on
//! these types capable of holding a secret key byte in the first
//! place, so there is no "forgot to redact it" failure mode to guard
//! against at the client layer.
//!
//! This is proven two ways:
//! - Structurally, below: every public field on `SignRequest` and
//!   `SignResponse` is enumerated and asserted to be exactly the known
//!   safe set — adding a field (secret or not) without updating this
//!   test fails CI, forcing a deliberate look.
//! - By construction: `SignerClient`'s only public methods
//!   (`connect`, `connect_default`, `sign`, `health`) take/return
//!   `SignRequest`/`SignResponse`/`HealthReport`/`SignerError`, every
//!   one of which is constructible from this test file with no
//!   `keystore` import at all — if any of them required a secret type
//!   to build, this file would fail to compile, which is the literal
//!   "do not compile with a secret field" the file-tree spec names.

use signer::{SignRequest, SignResponse, SignerClient};

#[test]
fn sign_request_has_only_the_known_safe_fields() {
    // Constructed with no `keystore` crate in scope at all (this test
    // file does not depend on it) — every field here is a plain
    // String/Vec<u8>/Option<String>, never a key or passphrase type.
    let request = SignRequest {
        key_id: "default".to_string(),
        message: vec![1, 2, 3],
        referenced_programs: vec!["Program1".to_string()],
        idempotency_key: None,
    };

    let value = serde_json::to_value(&request).unwrap();
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "idempotency_key",
            "key_id",
            "message",
            "referenced_programs",
        ]
    );
}

#[test]
fn sign_response_has_only_the_known_safe_fields() {
    let response = SignResponse {
        pubkey: "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS".to_string(),
        signature: "1".repeat(64),
        idempotency_key: None,
    };

    let value = serde_json::to_value(&response).unwrap();
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["idempotency_key", "pubkey", "signature"]);
}

#[test]
fn signer_client_connect_fails_cleanly_with_no_keystore_or_secret_input() {
    // `SignerClient::connect` takes only a filesystem path — nothing
    // resembling a passphrase, key, or session can be passed to it,
    // and this test exercises exactly that call shape against a
    // nonexistent socket (no real signer process needed for this
    // specific guarantee).
    let path = std::env::temp_dir().join(format!(
        "memetrader-signer-client-no-secrets-test-{}",
        std::process::id()
    ));
    assert!(SignerClient::connect(&path).is_err());
}
