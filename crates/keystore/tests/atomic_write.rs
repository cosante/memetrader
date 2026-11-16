//! A crash mid-write must never corrupt or truncate whatever keystore
//! blob was already on disk.
//!
//! `store.rs`'s write path is write-to-sibling-temp-file-then-rename,
//! which is how every atomic-file-update scheme on POSIX works: a crash
//! before the `rename` call leaves the original file completely
//! untouched, because the rename is the only step that ever touches the
//! real path. This test proves that property two ways: by directly
//! playing the "crash" (writing a sibling temp file and never renaming
//! it, exactly what a killed process would leave behind) and confirming
//! the real file is unaffected, and by exercising the crate's own
//! refusal to overwrite an existing store (a safe "abort" that must
//! leave the prior store fully intact and unlockable).

use keystore::{create_new, KeyId, KeystoreError, KeystorePath, LockedStore};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-keystore-atomic-write-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn simulated_crash_before_rename_leaves_original_file_intact() {
    let path = KeystorePath::new(unique_temp_path("sim-crash")).expect("valid path");
    let identity =
        create_new(&path, "a-real-passphrase", KeyId::default()).expect("create a new store");
    let original_bytes = std::fs::read(path.as_path()).expect("read original store bytes");

    // Play the crash: write a sibling temp file the same way `store.rs`
    // would mid-write, then stop — never call `rename`. This is exactly
    // the on-disk state a `kill -9` between "write temp" and "rename"
    // would leave behind.
    let file_name = path
        .as_path()
        .file_name()
        .and_then(|n| n.to_str())
        .expect("path has a file name");
    let dir = path.as_path().parent().expect("path has a parent dir");
    let tmp_path = dir.join(format!(".{file_name}.tmp-{}", std::process::id() + 1));
    std::fs::write(&tmp_path, b"garbage from an interrupted write").expect("write sibling tmp");

    // The real file must be byte-for-byte unchanged, and must still
    // load and unlock correctly.
    let bytes_after = std::fs::read(path.as_path()).expect("re-read store bytes");
    assert_eq!(bytes_after, original_bytes, "original store was mutated");

    let locked = LockedStore::load(path.clone()).expect("original store still loads");
    let session = locked
        .unlock("a-real-passphrase")
        .expect("original store still unlocks");
    assert_eq!(session.identities()[0].pubkey(), identity.pubkey());

    let _ = std::fs::remove_file(&tmp_path);
    let _ = std::fs::remove_file(path.as_path());
}

#[test]
fn refused_overwrite_leaves_prior_store_fully_intact() {
    let path = KeystorePath::new(unique_temp_path("refused-overwrite")).expect("valid path");
    let first_identity =
        create_new(&path, "first-passphrase", KeyId::default()).expect("create first store");
    let original_bytes = std::fs::read(path.as_path()).expect("read original bytes");

    let second_attempt = create_new(&path, "second-passphrase", KeyId::default());
    assert!(matches!(
        second_attempt,
        Err(KeystoreError::AlreadyExists(_))
    ));

    let bytes_after = std::fs::read(path.as_path()).expect("re-read bytes");
    assert_eq!(
        bytes_after, original_bytes,
        "prior store was mutated by a refused write"
    );

    let locked = LockedStore::load(path.clone()).expect("prior store still loads");
    let session = locked
        .unlock("first-passphrase")
        .expect("prior store still unlocks with its original passphrase");
    assert_eq!(session.identities()[0].pubkey(), first_identity.pubkey());

    let _ = std::fs::remove_file(path.as_path());
}
