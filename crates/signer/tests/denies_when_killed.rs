//! Kill file makes the server refuse new signatures.

use std::sync::Arc;

use keystore::{create_new, KeyId, KeystorePath, LockedStore};
use kill::{FileKillSwitch, KillFilePath, KillSource, KillSwitch, OwnerTrip};
use signer::allowlist::AllowedProgramSet;
use signer::server::{SignService, SignerServer};
use signer::{SignRequest, SignerError};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-signer-denies-killed-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn a_tripped_kill_switch_denies_an_otherwise_valid_sign_request() {
    let keystore_path = KeystorePath::new(unique_temp_path("keystore")).unwrap();
    create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();

    let kill_path = unique_temp_path("KILL");
    let kill_switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));
    kill_switch
        .trip(OwnerTrip(Some("simulated owner trip for test".into())).into_reason())
        .unwrap();

    let service = SignerServer::new(
        session,
        AllowedProgramSet::new(["Program1".to_string()]),
        Arc::new(kill_switch),
    );

    let result = service.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"should never be signed".to_vec(),
        referenced_programs: vec!["Program1".to_string()],
        idempotency_key: None,
    });

    assert!(matches!(result, Err(SignerError::Killed)));

    // Health must still report the trip (never silently hide it)
    // without itself leaking anything secret.
    let report = service.health().unwrap();
    assert!(report.tripped);

    let _ = std::fs::remove_file(keystore_path.as_path());
    let _ = std::fs::remove_file(&kill_path);
}

#[test]
fn tripping_after_the_server_is_constructed_still_denies_the_next_request() {
    // The kill switch is file-backed and checked fresh on every call —
    // a trip that happens after `SignerServer::new` (e.g. the owner
    // runs `memetrader-kill trip` while the daemon is already running)
    // must still deny the very next request, with no need to restart
    // the process.
    let keystore_path = KeystorePath::new(unique_temp_path("keystore-late-trip")).unwrap();
    create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();

    let kill_path = unique_temp_path("KILL-late");
    let kill_switch = FileKillSwitch::new(KillFilePath::new(kill_path.clone()));
    let service = SignerServer::new(
        session,
        AllowedProgramSet::new(["Program1".to_string()]),
        Arc::new(kill_switch.clone()),
    );

    let before = service.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"first, before the trip".to_vec(),
        referenced_programs: vec!["Program1".to_string()],
        idempotency_key: None,
    });
    assert!(before.is_ok());

    kill_switch.trip(OwnerTrip(None).into_reason()).unwrap();

    let after = service.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"second, after the trip".to_vec(),
        referenced_programs: vec!["Program1".to_string()],
        idempotency_key: None,
    });
    assert!(matches!(after, Err(SignerError::Killed)));

    let _ = std::fs::remove_file(keystore_path.as_path());
    let _ = std::fs::remove_file(&kill_path);
}
