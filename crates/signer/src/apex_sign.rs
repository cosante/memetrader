//! ApeX private-header and zk-key signing stays inside this process.
//!
//! This is a generic, self-contained ed25519 signing path over a
//! caller-supplied header payload — it does not wrap any real ApeX
//! (or any other venue's) private API; that integration is explicitly
//! out of scope for this crate (see `fp-04-signer.md`'s "Out of
//! scope"). What belongs here, and only here, is: whatever header
//! bytes a future `venues`/`apex` crate (FP-23/FP-24) needs signed
//! with the owner's key get signed in this process and never leave it
//! as anything but the finished signature — the raw key byte never
//! crosses into `venues`/`apex`, MCP, or any other crate.
//!
//! Uses `ed25519-dalek` directly (distinct from the `solana_sdk`
//! `Signer` path in `lib.rs`) since a venue's private header format is
//! not necessarily a Solana transaction message and should not be
//! forced to look like one.

use ed25519_dalek::{Signer as DalekSign, SigningKey};
use keystore::UnlockedKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::error::{SignerError, SignerResult};

/// The fields of a venue header this crate signs. Deliberately generic
/// (nonce + timestamp + an opaque body hash/bytes) rather than tied to
/// one venue's exact wire format, which isn't integrated yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApexHeaderPayload {
    pub nonce: String,
    pub timestamp_unix_ms: i64,
    pub body: Vec<u8>,
}

impl ApexHeaderPayload {
    /// Deterministic bytes to sign: a fixed field order so the same
    /// payload always produces the same signature, independent of any
    /// JSON key-ordering concerns.
    fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.nonce.len() + 8 + self.body.len() + 2);
        out.extend_from_slice(&(self.nonce.len() as u32).to_be_bytes());
        out.extend_from_slice(self.nonce.as_bytes());
        out.extend_from_slice(&self.timestamp_unix_ms.to_be_bytes());
        out.extend_from_slice(&self.body);
        out
    }
}

/// A signed header, ready to hand back to whichever crate asked for
/// it. `pubkey`/`signature` are base58, same as [`crate::SignResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApexSignedHeader {
    pub payload: ApexHeaderPayload,
    pub pubkey: String,
    pub signature: String,
}

/// Sign `payload` with `key`'s raw material, which never leaves this
/// function as anything but the finished [`ApexSignedHeader`].
pub fn sign_apex_header(
    key: &UnlockedKey,
    payload: ApexHeaderPayload,
) -> SignerResult<ApexSignedHeader> {
    let raw = key.expose_secret_bytes();
    // `Keypair::to_bytes()` layout (see `keystore::UnlockedKey`): the
    // first 32 bytes are the ed25519 secret/seed; `SigningKey` only
    // needs those, not the trailing 32-byte public key.
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&raw[0..32]);
    let signing_key = SigningKey::from_bytes(&secret);
    // `secret` is our own stack copy, distinct from `key`'s own
    // zeroize-on-drop storage; scrub it ourselves once `signing_key`
    // (which copies what it needs internally) exists.
    secret.zeroize();

    let message = payload.canonical_bytes();
    let signature = signing_key.sign(&message);
    let pubkey = key.identity().pubkey();
    let sol_signature = solana_sdk::signature::Signature::from(signature.to_bytes());

    Ok(ApexSignedHeader {
        payload,
        pubkey: pubkey.to_string(),
        signature: sol_signature.to_string(),
    })
}

/// Verify a previously produced [`ApexSignedHeader`] — used by this
/// crate's own tests and available to any future crate that wants to
/// re-check a signature without re-deriving trust from this process.
pub fn verify_apex_header(signed: &ApexSignedHeader) -> SignerResult<()> {
    use ed25519_dalek::{Signature as DalekSignature, Verifier, VerifyingKey};
    use std::str::FromStr;

    let pubkey = solana_sdk::pubkey::Pubkey::from_str(&signed.pubkey)
        .map_err(|_| SignerError::Protocol("malformed pubkey in signed header".to_string()))?;
    let verifying_key = VerifyingKey::from_bytes(&pubkey.to_bytes())
        .map_err(|_| SignerError::Protocol("malformed pubkey bytes".to_string()))?;

    let signature_bytes: [u8; 64] = solana_sdk::signature::Signature::from_str(&signed.signature)
        .map_err(|_| SignerError::Protocol("malformed signature in signed header".to_string()))?
        .into();
    let signature = DalekSignature::from_bytes(&signature_bytes);

    verifying_key
        .verify(&signed.payload.canonical_bytes(), &signature)
        .map_err(|_| SignerError::Protocol("apex header signature failed verification".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keystore::{create_new, KeyId, KeystorePath, LockedStore};

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-signer-apex-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn signs_and_verifies_a_fixture_header() {
        let path = KeystorePath::new(unique_temp_path("apex-sign")).unwrap();
        create_new(&path, "throwaway-pass", KeyId::default()).unwrap();
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("throwaway-pass").unwrap();
        let key = session.key(&KeyId::default()).unwrap();

        let payload = ApexHeaderPayload {
            nonce: "nonce-1".to_string(),
            timestamp_unix_ms: 1_700_000_000_000,
            body: b"order-body-fixture".to_vec(),
        };

        let signed = sign_apex_header(key, payload.clone()).unwrap();
        assert_eq!(signed.payload, payload);
        verify_apex_header(&signed).expect("signature verifies");

        let _ = std::fs::remove_file(path.as_path());
    }

    #[test]
    fn tampered_body_fails_verification() {
        let path = KeystorePath::new(unique_temp_path("apex-tamper")).unwrap();
        create_new(&path, "throwaway-pass", KeyId::default()).unwrap();
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("throwaway-pass").unwrap();
        let key = session.key(&KeyId::default()).unwrap();

        let payload = ApexHeaderPayload {
            nonce: "nonce-2".to_string(),
            timestamp_unix_ms: 1_700_000_000_001,
            body: b"original-body".to_vec(),
        };
        let mut signed = sign_apex_header(key, payload).unwrap();
        signed.payload.body = b"tampered-body".to_vec();

        assert!(verify_apex_header(&signed).is_err());

        let _ = std::fs::remove_file(path.as_path());
    }
}
