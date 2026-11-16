//! `keystore`: encrypted on-disk keystore. The only crate in this
//! workspace that holds raw secret key bytes, and only in memory, only
//! after a successful unlock.
//!
//! Public API surface is deliberately small: create a store, unlock it,
//! list public identities. **There is no export function.** Nothing in
//! this crate, and nothing an MCP tool built on top of it should ever
//! add, can raise a spend cap, clear the kill switch, or dump a secret
//! key back out to a caller.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-03-keystore.md` and
//! `plans/ss-2026-11-15/file-tree/03-keystore.md` for the full spec this
//! crate implements.

#![forbid(unsafe_code)]

mod acl;
mod create;
mod crypto;
mod error;
mod identity;
mod passphrase;
mod paths;
mod session;
mod store;

pub use acl::{PeerIdentity, SessionAcl};
pub use create::create_new;
pub use error::{KeystoreError, KeystoreResult};
pub use identity::{KeyId, PublicIdentity};
pub use passphrase::read_passphrase;
pub use paths::{KeystorePath, KEYSTORE_PATH_ENV};
pub use session::{UnlockedKey, UnlockedSession};
pub use store::LockedStore;

/// Read-only, passphrase-free operations any keystore-backed store
/// supports: listing which public keys exist. Implemented by
/// [`LockedStore`]. MCP tools should only ever be handed something
/// behind this trait, never an [`Unlock`]-capable type.
pub trait Keystore {
    /// Public identities of every key in this store.
    fn identities(&self) -> KeystoreResult<Vec<(KeyId, PublicIdentity)>>;
}

impl Keystore for LockedStore {
    fn identities(&self) -> KeystoreResult<Vec<(KeyId, PublicIdentity)>> {
        LockedStore::identities(self)
    }
}

/// Operations that require the real passphrase and produce raw secret
/// bytes in memory. Implemented by [`LockedStore`]. Only the owner's own
/// tooling and the `signer` crate (FP-04) should ever call this — never
/// an MCP tool.
pub trait Unlock {
    /// Decrypt every key in this store, producing an [`UnlockedSession`].
    fn unlock(&self, passphrase: &str) -> KeystoreResult<UnlockedSession>;
}

impl Unlock for LockedStore {
    fn unlock(&self, passphrase: &str) -> KeystoreResult<UnlockedSession> {
        LockedStore::unlock(self, passphrase)
    }
}
