//! ApeX header signing fixtures, no live keys.

use keystore::{create_new, KeyId, KeystorePath, LockedStore};
use signer::apex_sign::{sign_apex_header, verify_apex_header, ApexHeaderPayload};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-signer-apex-headers-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn a_throwaway_key_signs_an_apex_header_fixture_and_it_verifies() {
    let keystore_path = KeystorePath::new(unique_temp_path("keystore")).unwrap();
    create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();
    let key = session.key(&KeyId::default()).expect("default key exists");

    let payload = ApexHeaderPayload {
        nonce: "fixture-nonce-001".to_string(),
        timestamp_unix_ms: 1_732_000_000_000,
        body: b"{\"side\":\"buy\",\"qty\":\"1\"}".to_vec(),
    };

    let signed = sign_apex_header(key, payload.clone()).expect("signing succeeds");
    assert_eq!(signed.payload, payload);
    assert!(!signed.signature.is_empty());

    verify_apex_header(&signed).expect("a freshly signed fixture header verifies");

    let _ = std::fs::remove_file(keystore_path.as_path());
}

#[test]
fn two_different_fixture_headers_produce_different_signatures() {
    let keystore_path = KeystorePath::new(unique_temp_path("keystore-distinct")).unwrap();
    create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();
    let key = session.key(&KeyId::default()).expect("default key exists");

    let first = sign_apex_header(
        key,
        ApexHeaderPayload {
            nonce: "a".to_string(),
            timestamp_unix_ms: 1,
            body: b"body-a".to_vec(),
        },
    )
    .unwrap();
    let second = sign_apex_header(
        key,
        ApexHeaderPayload {
            nonce: "b".to_string(),
            timestamp_unix_ms: 2,
            body: b"body-b".to_vec(),
        },
    )
    .unwrap();

    assert_ne!(first.signature, second.signature);
    assert_eq!(first.pubkey, second.pubkey, "same key signs both");

    let _ = std::fs::remove_file(keystore_path.as_path());
}
