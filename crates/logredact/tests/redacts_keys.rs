//! Fake key material never appears in formatted log output, whatever
//! shape it arrives in: a structured field, free text, an `sk-` token, an
//! `APEX-` token, or a bip39-style seed phrase. All values here are
//! fabricated for the test and are not real secrets.

use logredact::testutil::{capture_redacted, CaptureBuf};
use logredact::RedactConfig;

#[test]
fn fake_private_key_never_appears_in_structured_field_or_message() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    let fake_secret_key = "FAKEsecretKEYbase58AAAABBBBCCCCDDDDEEEEFFFFGGGGHHHHIIIIJJJJKKKKLLLLMM";
    tracing::info!(secret_key = fake_secret_key, "loaded signer key material");
    tracing::info!("private_key={}", fake_secret_key);

    let out = buf.contents();
    assert!(
        !out.contains(fake_secret_key),
        "raw secret leaked into log output: {out}"
    );
    assert!(out.contains("[REDACTED:"));
}

#[test]
fn fake_sk_token_never_appears_in_output() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    let fake_token = "sk-FAKEtotallynotarealtoken1234567890";
    tracing::warn!("using api token {}", fake_token);

    let out = buf.contents();
    assert!(!out.contains(fake_token), "sk- token leaked: {out}");
}

#[test]
fn fake_apex_token_never_appears_in_output() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    let fake_token = "APEX-FAKEnotarealtoken99887766";
    tracing::info!("apex credential {}", fake_token);

    let out = buf.contents();
    assert!(!out.contains(fake_token), "APEX- token leaked: {out}");
}

#[test]
fn fake_seed_phrase_never_appears_in_output() {
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(RedactConfig::new(), buf.clone());

    tracing::info!(
        "seed: apple banana cherry delta eagle forest grape harbor igloo jungle kite lemon"
    );

    let out = buf.contents();
    assert!(
        !out.contains("apple banana cherry"),
        "seed phrase leaked: {out}"
    );
}

#[test]
fn owner_deny_substring_is_redacted() {
    let mut config = RedactConfig::new();
    config.deny("supersecretwalletlabel");
    let buf = CaptureBuf::new();
    let _guard = capture_redacted(config, buf.clone());

    tracing::info!("trading from wallet supersecretwalletlabel");

    let out = buf.contents();
    assert!(!out.contains("supersecretwalletlabel"));
    assert!(out.contains("[REDACTED:custom]"));
}
