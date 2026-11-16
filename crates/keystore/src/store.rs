//! On-disk file layout for the encrypted keystore, and atomic rewrite of
//! that file.
//!
//! The file is JSON with two parts: a cleartext list of each key's id
//! and public key (so [`LockedStore::identities`] can answer MCP-safe
//! listing requests without ever asking for a passphrase), and one
//! Argon2id/XChaCha20-Poly1305-sealed blob holding every key's raw
//! secret bytes.

use crate::crypto;
use crate::error::{KeystoreError, KeystoreResult};
use crate::identity::{KeyId, PublicIdentity};
use crate::paths::KeystorePath;
use crate::session::{UnlockedKey, UnlockedSession};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

const FORMAT_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyMeta {
    id: String,
    pubkey: String,
}

/// The secret payload, sealed inside `ciphertext` and never written to
/// disk any other way.
#[derive(Serialize, Deserialize)]
struct KeyRecord {
    id: String,
    /// 64-byte Solana keypair bytes (`Keypair::to_bytes()` layout).
    secret_bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct StoreFile {
    version: u8,
    keys_meta: Vec<KeyMeta>,
    salt: Vec<u8>,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

/// A keystore file as read from disk: public identities are already
/// known, but every secret byte is still behind the passphrase.
pub struct LockedStore {
    path: KeystorePath,
    file: StoreFile,
}

impl LockedStore {
    /// Load an existing keystore file. Fails with
    /// [`KeystoreError::NotFound`] if nothing is there yet — use
    /// `create::create_new` to make one.
    pub fn load(path: KeystorePath) -> KeystoreResult<Self> {
        if !path.as_path().exists() {
            return Err(KeystoreError::NotFound(path.as_path().to_path_buf()));
        }
        let bytes = std::fs::read(path.as_path())?;
        let file: StoreFile = serde_json::from_slice(&bytes)?;
        Ok(Self { path, file })
    }

    /// Public identities of every key in this store — no passphrase
    /// required, safe for an MCP `list_identities`-style tool.
    pub fn identities(&self) -> KeystoreResult<Vec<(KeyId, PublicIdentity)>> {
        self.file
            .keys_meta
            .iter()
            .map(|meta| {
                let pubkey = meta
                    .pubkey
                    .parse::<solana_sdk::pubkey::Pubkey>()
                    .map_err(|_| KeystoreError::UnknownKeyId(meta.id.clone()))?;
                Ok((KeyId::new(meta.id.clone()), PublicIdentity::new(pubkey)))
            })
            .collect()
    }

    /// Decrypt every key in this store with `passphrase` and hand back
    /// an [`UnlockedSession`] holding the raw bytes in memory.
    pub fn unlock(&self, passphrase: &str) -> KeystoreResult<UnlockedSession> {
        if passphrase.is_empty() {
            return Err(KeystoreError::EmptyPassphrase);
        }
        let plaintext = crypto::open(
            passphrase,
            &self.file.salt,
            &self.file.nonce,
            &self.file.ciphertext,
        )?;
        let records: Vec<KeyRecord> = serde_json::from_slice(&plaintext)?;
        let keys = records
            .into_iter()
            .map(|record| {
                let bytes: [u8; 64] = record
                    .secret_bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| KeystoreError::DecryptionFailed)?;
                Ok(UnlockedKey::from_bytes(KeyId::new(record.id), bytes))
            })
            .collect::<KeystoreResult<Vec<_>>>()?;
        tracing::info!(
            keystore_path = %self.path.as_path().display(),
            key_count = keys.len(),
            "keystore unlocked"
        );
        Ok(UnlockedSession::new(keys))
    }
}

/// Build the on-disk file for a brand-new store holding exactly one key,
/// and write it atomically. Used by `create.rs`.
pub(crate) fn write_new_single_key(
    path: &KeystorePath,
    passphrase: &str,
    id: &KeyId,
    pubkey: &solana_sdk::pubkey::Pubkey,
    secret_bytes: [u8; 64],
) -> KeystoreResult<()> {
    if path.as_path().exists() {
        return Err(KeystoreError::AlreadyExists(path.as_path().to_path_buf()));
    }

    let record = KeyRecord {
        id: id.as_str().to_string(),
        secret_bytes: secret_bytes.to_vec(),
    };
    let plaintext = serde_json::to_vec(&vec![record])?;
    let (salt, nonce, ciphertext) = crypto::seal(passphrase, &plaintext)?;

    let file = StoreFile {
        version: FORMAT_VERSION,
        keys_meta: vec![KeyMeta {
            id: id.as_str().to_string(),
            pubkey: pubkey.to_string(),
        }],
        salt,
        nonce,
        ciphertext,
    };

    atomic_write(path.as_path(), &file)
}

/// Write `file` to `path` atomically: serialize to a sibling temp file,
/// fsync it, then `rename` it over `path`. `rename` within the same
/// directory is atomic on POSIX filesystems, so a crash at any point
/// before the rename leaves whatever was already at `path` untouched,
/// and a crash after the rename leaves the fully-written new file.
fn atomic_write(path: &Path, file: &StoreFile) -> KeystoreResult<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let dir = dir.unwrap_or_else(|| Path::new("."));

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("keystore");
    let tmp_path = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));

    let json = serde_json::to_vec_pretty(file)?;
    {
        let mut tmp = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tmp.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        tmp.write_all(&json)?;
        tmp.sync_all()?;
    }

    let rename_result = std::fs::rename(&tmp_path, path);
    if rename_result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    rename_result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::signature::Keypair;
    use solana_sdk::signer::Signer;

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-keystore-store-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ))
    }

    #[test]
    fn write_then_load_then_unlock_round_trips() {
        let path = KeystorePath::new(unique_temp_path("roundtrip")).unwrap();
        let kp = Keypair::new();
        let id = KeyId::default();

        write_new_single_key(&path, "pass-phrase", &id, &kp.pubkey(), kp.to_bytes()).unwrap();

        let locked = LockedStore::load(path.clone()).unwrap();
        let identities = locked.identities().unwrap();
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].1.pubkey(), kp.pubkey());

        let session = locked.unlock("pass-phrase").unwrap();
        assert_eq!(session.identities()[0].pubkey(), kp.pubkey());

        let _ = std::fs::remove_file(path.as_path());
    }

    #[test]
    fn refuses_to_overwrite_existing_store() {
        let path = KeystorePath::new(unique_temp_path("no-overwrite")).unwrap();
        let kp = Keypair::new();
        let id = KeyId::default();
        write_new_single_key(&path, "pass-phrase", &id, &kp.pubkey(), kp.to_bytes()).unwrap();

        let second_kp = Keypair::new();
        let result = write_new_single_key(
            &path,
            "pass-phrase",
            &id,
            &second_kp.pubkey(),
            second_kp.to_bytes(),
        );
        assert!(matches!(result, Err(KeystoreError::AlreadyExists(_))));

        // The original store must still load and unlock to the first
        // keypair, unaffected by the refused second write.
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("pass-phrase").unwrap();
        assert_eq!(session.identities()[0].pubkey(), kp.pubkey());

        let _ = std::fs::remove_file(path.as_path());
    }
}
