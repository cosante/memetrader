//! Create a store, list its identities without a passphrase, unlock it
//! with the right one, and confirm an empty passphrase is refused at
//! every entry point.

use keystore::{create_new, KeyId, KeystoreError, KeystorePath, LockedStore};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-keystore-integration-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn create_then_list_then_unlock_then_sign_prep() {
    let path = KeystorePath::new(unique_temp_path("full-flow")).expect("valid path");
    let identity =
        create_new(&path, "a-real-passphrase", KeyId::default()).expect("create a new store");

    // List without ever supplying a passphrase.
    let locked = LockedStore::load(path.clone()).expect("load the store back");
    let identities = locked.identities().expect("list public identities");
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0].1.pubkey(), identity.pubkey());

    // Unlock with the right passphrase and reach "sign-prep": the point
    // where the unlocked key's raw bytes are available to whatever
    // would build a signature (the real signing lives in the `signer`
    // crate, FP-04; here we only confirm the bytes come back intact and
    // of the expected shape).
    let session = locked
        .unlock("a-real-passphrase")
        .expect("unlock with right passphrase");
    let key = session
        .key(&KeyId::default())
        .expect("the default key exists");
    assert_eq!(key.identity().pubkey(), identity.pubkey());
    assert_eq!(key.expose_secret_bytes().len(), 64);

    let _ = std::fs::remove_file(path.as_path());
}

#[test]
fn unlock_with_wrong_passphrase_is_refused() {
    let path = KeystorePath::new(unique_temp_path("wrong-pass")).expect("valid path");
    create_new(&path, "a-real-passphrase", KeyId::default()).expect("create a new store");

    let locked = LockedStore::load(path.clone()).expect("load the store back");
    let result = locked.unlock("definitely-not-it");
    assert!(matches!(result, Err(KeystoreError::DecryptionFailed)));

    let _ = std::fs::remove_file(path.as_path());
}

#[test]
fn empty_passphrase_is_refused_on_create() {
    let path = KeystorePath::new(unique_temp_path("empty-create")).expect("valid path");
    let result = create_new(&path, "", KeyId::default());
    assert!(matches!(result, Err(KeystoreError::EmptyPassphrase)));
    assert!(!path.as_path().exists(), "no file should be left behind");
}

#[test]
fn empty_passphrase_is_refused_on_unlock() {
    let path = KeystorePath::new(unique_temp_path("empty-unlock")).expect("valid path");
    create_new(&path, "a-real-passphrase", KeyId::default()).expect("create a new store");

    let locked = LockedStore::load(path.clone()).expect("load the store back");
    let result = locked.unlock("");
    assert!(matches!(result, Err(KeystoreError::EmptyPassphrase)));

    let _ = std::fs::remove_file(path.as_path());
}
