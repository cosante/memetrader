//! Argon2id key derivation + XChaCha20-Poly1305 authenticated encryption
//! for sealing/opening the keystore's secret payload.
//!
//! Deliberately returns one generic [`crate::error::KeystoreError::DecryptionFailed`]
//! for every KDF or AEAD failure mode (wrong passphrase, truncated
//! ciphertext, corrupted tag) — a more specific error would be an oracle
//! that helps an attacker tell a wrong passphrase apart from corrupted
//! data.

use crate::error::{KeystoreError, KeystoreResult};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use secrecy::{ExposeSecret, Secret};

/// Salt length for Argon2id, in bytes.
pub const SALT_LEN: usize = 16;
/// Nonce length for XChaCha20-Poly1305, in bytes.
pub const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

/// Argon2id parameters: 19 MiB memory, 2 iterations, 1 degree of
/// parallelism — heavier than the crate default so a brute-force
/// attacker pays real cost per guess, while staying well under a second
/// on ordinary hardware.
fn argon2_params() -> Params {
    Params::new(19 * 1024, 2, 1, Some(KEY_LEN)).expect("static argon2 params are valid")
}

fn derive_key(passphrase: &str, salt: &[u8]) -> KeystoreResult<Secret<[u8; KEY_LEN]>> {
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon2_params());
    let mut out = [0u8; KEY_LEN];
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut out)
        .map_err(|_| KeystoreError::DecryptionFailed)?;
    Ok(Secret::new(out))
}

/// Seal `plaintext` under a key derived from `passphrase`. Returns
/// `(salt, nonce, ciphertext)`; the caller persists all three in the
/// store file. A fresh random salt and nonce are generated every call,
/// so sealing the same plaintext twice never produces the same bytes.
pub fn seal(passphrase: &str, plaintext: &[u8]) -> KeystoreResult<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    if passphrase.is_empty() {
        return Err(KeystoreError::EmptyPassphrase);
    }

    let mut rng = rand::thread_rng();
    let mut salt = [0u8; SALT_LEN];
    rng.fill_bytes(&mut salt);

    let key = derive_key(passphrase, &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.expose_secret())
        .map_err(|_| KeystoreError::DecryptionFailed)?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| KeystoreError::DecryptionFailed)?;

    Ok((salt.to_vec(), nonce_bytes.to_vec(), ciphertext))
}

/// Open a blob previously produced by [`seal`]. Returns
/// `DecryptionFailed` for a wrong passphrase, a truncated salt/nonce, or
/// a corrupted/tampered ciphertext — never a more specific variant.
pub fn open(
    passphrase: &str,
    salt: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
) -> KeystoreResult<Vec<u8>> {
    if passphrase.is_empty() {
        return Err(KeystoreError::EmptyPassphrase);
    }
    if salt.len() != SALT_LEN || nonce.len() != NONCE_LEN {
        return Err(KeystoreError::DecryptionFailed);
    }

    let key = derive_key(passphrase, salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.expose_secret())
        .map_err(|_| KeystoreError::DecryptionFailed)?;
    let nonce = XNonce::from_slice(nonce);

    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| KeystoreError::DecryptionFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_with_correct_passphrase() {
        let plaintext = b"super secret payload bytes";
        let (salt, nonce, ciphertext) = seal("correct-horse-battery-staple", plaintext).unwrap();
        let opened = open("correct-horse-battery-staple", &salt, &nonce, &ciphertext).unwrap();
        assert_eq!(opened, plaintext);
    }

    #[test]
    fn wrong_passphrase_fails_to_open() {
        let plaintext = b"super secret payload bytes";
        let (salt, nonce, ciphertext) = seal("correct-horse-battery-staple", plaintext).unwrap();
        let result = open("wrong-passphrase", &salt, &nonce, &ciphertext);
        assert!(matches!(result, Err(KeystoreError::DecryptionFailed)));
    }

    #[test]
    fn empty_passphrase_is_refused_on_seal() {
        let result = seal("", b"anything");
        assert!(matches!(result, Err(KeystoreError::EmptyPassphrase)));
    }

    #[test]
    fn two_seals_of_the_same_plaintext_differ() {
        let (_, _, ct1) = seal("same-passphrase", b"same plaintext").unwrap();
        let (_, _, ct2) = seal("same-passphrase", b"same plaintext").unwrap();
        assert_ne!(
            ct1, ct2,
            "salt/nonce reuse would make ciphertexts identical"
        );
    }

    #[test]
    fn tampered_ciphertext_fails_to_open() {
        let (salt, nonce, mut ciphertext) = seal("pass", b"plaintext bytes").unwrap();
        let last = ciphertext.len() - 1;
        ciphertext[last] ^= 0xFF;
        let result = open("pass", &salt, &nonce, &ciphertext);
        assert!(matches!(result, Err(KeystoreError::DecryptionFailed)));
    }
}
