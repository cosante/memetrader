//! Throwaway key signs a fixture message, end to end through the real
//! wire protocol and a real UNIX socket — not just the in-process
//! `SignService` call (that path is covered by `src/server.rs`'s own
//! unit tests).

use std::sync::Arc;

use keystore::{create_new, KeyId, KeystorePath, LockedStore};
use signer::allowlist::AllowedProgramSet;
use signer::server::{bind_socket, SignService, SignerServer};
use signer::{SignRequest, SignerClient};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-signer-signs-message-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn not_tripped_kill(label: &str) -> Arc<dyn kill::KillSwitch + Send + Sync> {
    Arc::new(kill::FileKillSwitch::new(kill::KillFilePath::new(
        unique_temp_path(label),
    )))
}

/// A short path under `/tmp` directly, not `std::env::temp_dir()` — on
/// macOS that can be a long `/var/folders/...` path, and a UNIX domain
/// socket path is limited to `sizeof(sockaddr_un.sun_path)` (~104-108
/// bytes), far shorter than a regular file path limit.
fn unique_socket_path(label: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!(
        "/tmp/mt-{label}-{}-{}.sock",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            % 1_000_000
    ))
}

#[test]
fn a_throwaway_key_signs_a_fixture_message_over_the_real_socket() {
    let keystore_path = KeystorePath::new(unique_temp_path("keystore")).unwrap();
    let identity = create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();

    let service: Arc<dyn SignService> = Arc::new(SignerServer::new(
        session,
        AllowedProgramSet::new(["Program1".to_string()]),
        not_tripped_kill("signs-message-kill"),
    ));

    let socket_path = unique_socket_path("signs-message");
    let listener = bind_socket(&socket_path).unwrap();
    // `serve_forever`, not `serve_once`: `SignerClient::connect` opens
    // and drops one probe connection before `sign` opens its own.
    let accept_service = Arc::clone(&service);
    std::thread::spawn(move || {
        let _ = signer::server::serve_forever(listener, accept_service);
    });

    let client = SignerClient::connect(&socket_path).unwrap();
    let response = client
        .sign(SignRequest {
            key_id: "default".to_string(),
            message: b"FP-04 fixture message".to_vec(),
            referenced_programs: vec!["Program1".to_string()],
            idempotency_key: None,
        })
        .unwrap();

    assert_eq!(response.pubkey, identity.pubkey().to_string());

    let signature: solana_sdk::signature::Signature = response.signature.parse().unwrap();
    assert!(signature.verify(identity.pubkey().as_ref(), b"FP-04 fixture message"));

    let _ = std::fs::remove_file(keystore_path.as_path());
    let _ = std::fs::remove_file(&socket_path);
}
