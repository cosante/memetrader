//! Generate a brand-new keypair into a brand-new store.

use crate::error::{KeystoreError, KeystoreResult};
use crate::identity::{KeyId, PublicIdentity};
use crate::paths::KeystorePath;
use crate::store;
use solana_sdk::signature::Keypair;
use solana_sdk::signer::Signer;

/// Create a new keystore at `path` holding one freshly generated ed25519
/// keypair, sealed under `passphrase`. Refuses an empty passphrase and
/// refuses to overwrite an existing store at `path`.
///
/// Returns the new key's public identity — the caller never sees the
/// secret bytes; they are written straight into the sealed store.
pub fn create_new(
    path: &KeystorePath,
    passphrase: &str,
    id: KeyId,
) -> KeystoreResult<PublicIdentity> {
    if passphrase.is_empty() {
        return Err(KeystoreError::EmptyPassphrase);
    }

    let keypair = Keypair::new();
    let pubkey = keypair.pubkey();
    store::write_new_single_key(path, passphrase, &id, &pubkey, keypair.to_bytes())?;

    tracing::info!(
        keystore_path = %path.as_path().display(),
        key_id = %id,
        pubkey = %pubkey,
        "created new keystore key"
    );

    Ok(PublicIdentity::new(pubkey))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-keystore-create-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn creates_a_loadable_store() {
        let path = KeystorePath::new(unique_temp_path("create")).unwrap();
        let identity = create_new(&path, "a-real-passphrase", KeyId::default()).unwrap();

        let locked = crate::store::LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("a-real-passphrase").unwrap();
        assert_eq!(session.identities()[0].pubkey(), identity.pubkey());

        let _ = std::fs::remove_file(path.as_path());
    }

    #[test]
    fn refuses_empty_passphrase() {
        let path = KeystorePath::new(unique_temp_path("empty-pass")).unwrap();
        let result = create_new(&path, "", KeyId::default());
        assert!(matches!(result, Err(KeystoreError::EmptyPassphrase)));
        assert!(!path.as_path().exists());
    }
}
