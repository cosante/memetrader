//! Owner-allowlisted leader wallets to copy. Read-only within this
//! crate — there is no save/write function anywhere in this module, the
//! same "agents cannot write this" convention `policy`'s own doc
//! comment and `strategy::copy::CopyStrategy`'s `copy_allowlist` both
//! already use. The owner builds a [`LeaderAllowlist`] once (from a
//! config file loaded by `ops`/`cli`, out of this crate's scope) and
//! hands it to [`crate::DefaultCopyEngine`].

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// One wallet the owner trusts enough to mirror on-chain, with a
/// human-readable label for logs/audit (never used for matching —
/// `address` is the only key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderWallet {
    pub address: String,
    pub label: String,
}

impl LeaderWallet {
    pub fn new(address: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            label: label.into(),
        }
    }
}

/// The set of addresses this crate will ever mirror. Equality is by
/// address only; two leaders with the same address and different
/// labels collapse to one entry (the last one inserted wins the
/// label), which matches the "address is the only real identity"
/// framing above.
#[derive(Debug, Clone, Default)]
pub struct LeaderAllowlist {
    wallets: HashSet<String>,
}

impl LeaderAllowlist {
    pub fn new(wallets: impl IntoIterator<Item = LeaderWallet>) -> Self {
        Self {
            wallets: wallets.into_iter().map(|w| w.address).collect(),
        }
    }

    pub fn contains(&self, address: &str) -> bool {
        self.wallets.contains(address)
    }

    pub fn len(&self) -> usize {
        self.wallets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.wallets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_allowlist_contains_nothing() {
        let allowlist = LeaderAllowlist::default();
        assert!(allowlist.is_empty());
        assert!(!allowlist.contains("anyone"));
    }

    #[test]
    fn a_wallet_added_to_the_allowlist_is_found_by_address() {
        let allowlist = LeaderAllowlist::new([LeaderWallet::new("kol1", "Top caller #1")]);
        assert_eq!(allowlist.len(), 1);
        assert!(allowlist.contains("kol1"));
        assert!(!allowlist.contains("someone-else"));
    }
}
