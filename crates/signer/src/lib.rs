//! `signer`: the one crate in this workspace, besides `keystore`
//! itself, allowed to hold raw secret key bytes in memory — and even
//! here, only transiently, inside [`KeyRefSigner::sign`] and
//! `apex_sign.rs`, never stored on this crate's own types. A separate
//! process from everything else: the lander, strategy, agents_runtime,
//! and every MCP tool talk to it only through [`SignerClient`], whose
//! wire types (`protocol.rs`) have no field that could carry a key.
//!
//! Non-negotiable trust boundary. No keys over MCP. The kill switch
//! (`kill`, FP-05) and the program allowlist (`allowlist.rs`) are
//! checked on every [`SignRequest`] before this process signs anything
//! — see [`server::SignerServer::handle_sign`].
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-04-signer.md` and
//! `plans/ss-2026-11-15/file-tree/04-signer.md` for the full spec this
//! crate implements.

#![forbid(unsafe_code)]

pub mod allowlist;
pub mod apex_sign;
pub mod client;
mod error;
pub mod health;
pub mod protocol;
pub mod server;
pub mod shutdown;

use solana_sdk::signer::Signer as SolanaSign;

pub use allowlist::AllowedProgramSet;
pub use client::SignerClient;
pub use error::{SignerError, SignerResult};
pub use health::HealthReport;
pub use protocol::{Request, Response, SignRequest, SignResponse};
pub use server::{SignService, SignerServer};
pub use shutdown::ShutdownGuard;

/// Something that can produce a signature for one public key. The
/// trust boundary this crate exists to enforce is "only a type behind
/// this trait, constructed from an already-[`keystore::Unlock`]ed
/// session, ever touches the raw bytes" — no implementor outside this
/// crate should exist.
pub trait Signer: Send + Sync {
    fn pubkey(&self) -> solana_sdk::pubkey::Pubkey;
    fn sign(&self, message: &[u8]) -> SignerResult<solana_sdk::signature::Signature>;
}

/// A [`Signer`] backed by one already-unlocked key. Does not own or
/// clone the key's secret bytes — it borrows them for exactly as long
/// as one [`Signer::sign`] call needs, reconstructing a
/// `solana_sdk::signature::Keypair` from `key.expose_secret_bytes()`
/// fresh on every call rather than caching it anywhere on `self`.
pub struct KeyRefSigner<'a> {
    key: &'a keystore::UnlockedKey,
}

impl<'a> KeyRefSigner<'a> {
    pub fn new(key: &'a keystore::UnlockedKey) -> Self {
        Self { key }
    }
}

impl Signer for KeyRefSigner<'_> {
    fn pubkey(&self) -> solana_sdk::pubkey::Pubkey {
        self.key.identity().pubkey()
    }

    fn sign(&self, message: &[u8]) -> SignerResult<solana_sdk::signature::Signature> {
        let bytes = self.key.expose_secret_bytes();
        let keypair: solana_sdk::signature::Keypair = bytes[..]
            .try_into()
            .map_err(|_| SignerError::MalformedKey(self.key.id().as_str().to_string()))?;
        Ok(keypair.sign_message(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keystore::{create_new, KeyId, KeystorePath, LockedStore};

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-signer-lib-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn key_ref_signer_signs_a_message_and_it_verifies() {
        let path = KeystorePath::new(unique_temp_path("sign")).unwrap();
        create_new(&path, "throwaway-pass", KeyId::default()).unwrap();
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("throwaway-pass").unwrap();
        let key = session.key(&KeyId::default()).unwrap();

        let signer = KeyRefSigner::new(key);
        let message = b"fixture message for FP-04";
        let signature = signer.sign(message).unwrap();

        assert!(signature.verify(signer.pubkey().as_ref(), message));

        let _ = std::fs::remove_file(path.as_path());
    }
}
