//! Public, MCP-safe identity types: a key's label and its public key.
//! Neither type can ever carry a secret byte — that is the whole point
//! of this module existing separately from [`crate::session`].

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use std::fmt;
use std::str::FromStr;

/// A human-chosen label identifying one key within a store. A store may
/// hold more than one key (for example a trading wallet and a launch
/// wallet); the id picks which one to unlock or list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyId(String);

impl KeyId {
    /// A new id from an owner-chosen label. Empty labels are not
    /// rejected here (that is a UX choice for `create.rs`'s caller); the
    /// type exists to keep ids out of raw `String` positions, not to
    /// validate content.
    pub fn new(label: impl Into<String>) -> Self {
        Self(label.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for KeyId {
    /// Stores created without an explicit label get one key named
    /// `"default"`.
    fn default() -> Self {
        Self("default".to_string())
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A key's public identity: its id and its public key. Safe to list over
/// MCP, log, or display anywhere — it is, by construction, public
/// information already visible on-chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicIdentity {
    pubkey: Pubkey,
}

impl PublicIdentity {
    pub fn new(pubkey: Pubkey) -> Self {
        Self { pubkey }
    }

    pub fn pubkey(&self) -> Pubkey {
        self.pubkey
    }
}

impl fmt::Display for PublicIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.pubkey)
    }
}

impl Serialize for PublicIdentity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.pubkey.to_string())
    }
}

impl<'de> Deserialize<'de> for PublicIdentity {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        let pubkey = Pubkey::from_str(&s).map_err(serde::de::Error::custom)?;
        Ok(Self { pubkey })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_id_defaults_to_default_label() {
        assert_eq!(KeyId::default().as_str(), "default");
    }

    #[test]
    fn public_identity_serializes_as_base58_string() {
        let pubkey = Pubkey::new_unique();
        let identity = PublicIdentity::new(pubkey);
        let json = serde_json::to_string(&identity).unwrap();
        assert_eq!(json, format!("\"{pubkey}\""));

        let roundtripped: PublicIdentity = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtripped, identity);
    }
}
