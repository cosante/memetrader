//! Stable content hashing for intents, used by the two-agent-agreement
//! check (DECISIONS.md item 6: "two-agent agreement for large actions").
//! Two agents proposing the *same* action should hash to the same value
//! regardless of field ordering noise introduced by serde round-tripping.

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::TypesError;

/// A hex-encoded SHA-256 digest of an intent's canonical JSON form. Two
/// `IntentHash`es being equal is the two-agent-agreement signal: both
/// agents independently derived the same action.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IntentHash(pub String);

impl std::fmt::Display for IntentHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Hashes any serializable intent via its canonical (serde_json, which
/// preserves struct field declaration order deterministically for a fixed
/// type) JSON encoding.
pub fn hash_intent<T: Serialize>(intent: &T) -> Result<IntentHash, TypesError> {
    let bytes = serde_json::to_vec(intent)
        .map_err(|e| TypesError::invalid("intent", format!("not serializable: {e}")))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    Ok(IntentHash(hex_encode(&digest)))
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
