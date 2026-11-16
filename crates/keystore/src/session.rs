//! `UnlockedSession`: the only place in this crate (or in the whole
//! workspace, once `signer` exists) where raw secret key bytes live in
//! memory. Zeroized on drop; deliberately not `Clone` so a session can
//! never be silently duplicated and outlive the scope that unlocked it.

use crate::identity::{KeyId, PublicIdentity};
use logredact::Sensitive;
use solana_sdk::signature::Keypair;
use solana_sdk::signer::Signer;
use zeroize::Zeroize;

/// 64 raw keypair bytes (32-byte secret + 32-byte public, Solana's
/// `Keypair::to_bytes()` layout), wrapped so it can never print itself.
#[derive(Zeroize)]
struct KeypairBytes([u8; 64]);

impl Default for KeypairBytes {
    fn default() -> Self {
        Self([0u8; 64])
    }
}

/// One unlocked key: its id, its (public, safe-to-log) identity, and its
/// raw secret bytes, which only [`UnlockedKey::expose_secret_bytes`]
/// (called by the `signer` crate, FP-04, and nothing else in this
/// workspace) can reach.
pub struct UnlockedKey {
    id: KeyId,
    identity: PublicIdentity,
    secret: Sensitive<KeypairBytes>,
}

impl UnlockedKey {
    pub(crate) fn from_bytes(id: KeyId, bytes: [u8; 64]) -> Self {
        let keypair: Keypair = (&bytes[..])
            .try_into()
            .expect("stored keypair bytes are well-formed");
        let identity = PublicIdentity::new(keypair.pubkey());
        Self {
            id,
            identity,
            secret: Sensitive::new(KeypairBytes(bytes)),
        }
    }

    pub fn id(&self) -> &KeyId {
        &self.id
    }

    pub fn identity(&self) -> PublicIdentity {
        self.identity
    }

    /// Deliberate, explicit access to the raw 64-byte keypair. Only the
    /// `signer` crate should ever call this.
    pub fn expose_secret_bytes(&self) -> &[u8; 64] {
        &self.secret.expose_secret().0
    }
}

impl std::fmt::Debug for UnlockedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnlockedKey")
            .field("id", &self.id)
            .field("identity", &self.identity)
            .field("secret", &self.secret)
            .finish()
    }
}

/// An unlocked keystore: one or more [`UnlockedKey`]s, held in memory
/// only for as long as this value is alive. Not `Clone`: a caller who
/// needs a second session unlocks it again, so the kill switch (FP-05)
/// can rely on there being no hidden extra copies floating around.
#[derive(Debug)]
pub struct UnlockedSession {
    keys: Vec<UnlockedKey>,
}

impl UnlockedSession {
    pub(crate) fn new(keys: Vec<UnlockedKey>) -> Self {
        Self { keys }
    }

    /// The public identities of every key in this session — safe to log
    /// or hand to an MCP tool.
    pub fn identities(&self) -> Vec<PublicIdentity> {
        self.keys.iter().map(UnlockedKey::identity).collect()
    }

    /// Look up one unlocked key by id.
    pub fn key(&self, id: &KeyId) -> Option<&UnlockedKey> {
        self.keys.iter().find(|k| k.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_raw_secret_bytes() {
        let kp = Keypair::new();
        let bytes = kp.to_bytes();
        let key = UnlockedKey::from_bytes(KeyId::default(), bytes);
        let shown = format!("{key:?}");
        // The raw bytes, decimal-formatted, would show up as a long run
        // of ASCII digits/commas if leaked; assert the wrapper's fixed
        // redacted marker is what's actually there.
        assert!(shown.contains("Sensitive(<redacted>)"));
        assert!(!shown.contains(&format!("{:?}", bytes)));
    }

    #[test]
    fn session_identities_match_unlocked_keys() {
        let kp = Keypair::new();
        let expected_pubkey = kp.pubkey();
        let key = UnlockedKey::from_bytes(KeyId::default(), kp.to_bytes());
        let session = UnlockedSession::new(vec![key]);
        let identities = session.identities();
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].pubkey(), expected_pubkey);
    }
}
