//! Public keys and transaction signatures are routine, non-secret
//! on-chain data that operators need to see in logs to debug anything.
//! They must stay visible — the crate's base58 pattern only fires when a
//! `secret`/`keypair`/`private` keyword sits directly in front of the
//! blob, which these do not have.

use logredact::testutil::{capture_redacted, CaptureBuf};
use logredact::RedactConfig;

#[test]
fn plain_pubkey_stays_visible() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    let pubkey = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin";
    tracing::info!(mint = pubkey, "observed new mint");

    let out = buf.contents();
    assert!(out.contains(pubkey), "plain pubkey was redacted: {out}");
}

#[test]
fn transaction_signature_stays_visible() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    // 64-byte-shaped base58, same length class as a secret key, but with
    // no secret/keypair/private keyword nearby — it is a signature field.
    let signature =
        "4ZrN8VYKj1Q7h2m9pL3xGk6sT5wVb2cXyZq1A8nF3dJh2uE9r6Yt4Lp7Mz3Wx1Vo5Qa2Rb8Nc9Sd4Te6Uf";
    tracing::info!(signature = signature, "landed transaction");

    let out = buf.contents();
    assert!(
        out.contains(signature),
        "transaction signature was redacted: {out}"
    );
}

#[test]
fn wallet_address_in_free_text_stays_visible() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    let address = "7nE1GmnMmDJjaJdYrtjcL9P3eWfJQV2mYkG4ApKzQsEb";
    tracing::info!("received transfer to {}", address);

    let out = buf.contents();
    assert!(out.contains(address), "wallet address was redacted: {out}");
}
