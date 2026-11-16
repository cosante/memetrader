//! `UnlockedSession` and `UnlockedKey` must never show a raw secret byte
//! through `{:?}` or `{}` formatting, however an operator happens to log
//! one.

use keystore::{create_new, KeyId, KeystorePath, LockedStore};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-keystore-no-secret-debug-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn unlocked_session_debug_has_no_secret_bytes() {
    let path = KeystorePath::new(unique_temp_path("session-debug")).expect("valid path");
    create_new(&path, "a-real-passphrase", KeyId::default()).expect("create a new store");

    let locked = LockedStore::load(path.clone()).expect("load the store back");
    let session = locked.unlock("a-real-passphrase").expect("unlock");
    let key = session.key(&KeyId::default()).expect("default key exists");
    let raw_bytes = *key.expose_secret_bytes();

    let session_debug = format!("{session:?}");
    let key_debug = format!("{key:?}");

    // The formatted debug output must not contain the raw byte values
    // rendered any way Rust's default array Debug would render them.
    assert!(!session_debug.contains(&format!("{raw_bytes:?}")));
    assert!(!key_debug.contains(&format!("{raw_bytes:?}")));
    assert!(key_debug.contains("Sensitive(<redacted>)"));

    let _ = std::fs::remove_file(path.as_path());
}
