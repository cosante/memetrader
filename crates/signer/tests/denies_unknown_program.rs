//! Unexpected program ID in a message is denied.

use std::sync::Arc;

use keystore::{create_new, KeyId, KeystorePath, LockedStore};
use kill::{FileKillSwitch, KillFilePath};
use signer::allowlist::AllowedProgramSet;
use signer::server::{SignService, SignerServer};
use signer::{SignRequest, SignerError};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-signer-denies-unknown-program-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn fresh_server(label: &str, allowed: &[&str]) -> (std::path::PathBuf, SignerServer) {
    let keystore_path = KeystorePath::new(unique_temp_path(label)).unwrap();
    create_new(&keystore_path, "throwaway-pass", KeyId::default()).unwrap();
    let locked = LockedStore::load(keystore_path.clone()).unwrap();
    let session = locked.unlock("throwaway-pass").unwrap();

    let kill_switch = FileKillSwitch::new(KillFilePath::new(unique_temp_path(&format!(
        "{label}-kill"
    ))));

    let server = SignerServer::new(
        session,
        AllowedProgramSet::new(allowed.iter().map(|s| s.to_string())),
        Arc::new(kill_switch),
    );
    (keystore_path.as_path().to_path_buf(), server)
}

#[test]
fn a_program_not_on_the_allowlist_is_denied() {
    let (keystore_path, server) = fresh_server("unknown-program", &["Program1", "Program2"]);

    let result = server.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"fixture".to_vec(),
        referenced_programs: vec!["ProgramEvil".to_string()],
        idempotency_key: None,
    });

    match result {
        Err(SignerError::UnauthorizedProgram(program)) => assert_eq!(program, "ProgramEvil"),
        other => panic!("expected UnauthorizedProgram, got {other:?}"),
    }

    let _ = std::fs::remove_file(&keystore_path);
}

#[test]
fn a_mix_of_allowed_and_unauthorized_programs_is_denied_as_a_whole() {
    let (keystore_path, server) = fresh_server("mixed-programs", &["Program1"]);

    let result = server.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"fixture".to_vec(),
        referenced_programs: vec!["Program1".to_string(), "ProgramEvil".to_string()],
        idempotency_key: None,
    });

    assert!(matches!(result, Err(SignerError::UnauthorizedProgram(_))));

    let _ = std::fs::remove_file(&keystore_path);
}

#[test]
fn an_empty_allowlist_denies_every_program() {
    let (keystore_path, server) = fresh_server("empty-allowlist", &[]);

    let result = server.handle_sign(SignRequest {
        key_id: "default".to_string(),
        message: b"fixture".to_vec(),
        referenced_programs: vec!["AnyProgramAtAll".to_string()],
        idempotency_key: None,
    });

    assert!(matches!(result, Err(SignerError::UnauthorizedProgram(_))));

    let _ = std::fs::remove_file(&keystore_path);
}
