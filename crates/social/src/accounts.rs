//! Other product accounts are separate; Cosante cannot mention them.
//! Per the owner's own standing ANONYMITY RULE
//! (`plans/memetrader.md`, 2026-11-18): memetrader's public side must
//! never link to the owner's real identity or any other product.

use serde::{Deserialize, Serialize};

/// Which account a draft targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountKind {
    /// @cosanteshills — the one approved public meme-market persona
    /// account. Subject to every rule in `cosante.rs`.
    Cosante,
    /// Any other owner-allowlisted account, named explicitly (never
    /// a Cosante-labeled handle) — not subject to Cosante's own
    /// independence rules, but still subject to the base linter's
    /// identity-leak check (`linter::identity_patterns`), since no
    /// memetrader-operated account should leak the owner's identity
    /// either.
    OtherAllowlisted { handle: String },
}

/// One owner-allowlisted posting account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostAccount {
    pub handle: String,
    pub kind: AccountKind,
}

impl PostAccount {
    pub fn cosante() -> Self {
        Self {
            handle: "cosanteshills".to_string(),
            kind: AccountKind::Cosante,
        }
    }

    pub fn is_cosante(&self) -> bool {
        matches!(self.kind, AccountKind::Cosante)
    }
}

/// Every other-portfolio product name Cosante must never mention, per
/// `monetization-map.md`'s own Cosante constraint ("other accounts, or
/// products (memetrader,
/// paid groups, ...)") and this session's own ANONYMITY RULE. Matched
/// case-insensitively as a substring by `linter::scan_products`.
pub const OTHER_PRODUCT_NAMES: &[&str] = &[
    "memetrader",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosante_constructor_builds_the_cosante_kind() {
        let account = PostAccount::cosante();
        assert!(account.is_cosante());
        assert_eq!(account.handle, "cosanteshills");
    }

    #[test]
    fn an_other_allowlisted_account_is_not_cosante() {
        let account = PostAccount {
            handle: "example_handle".to_string(),
            kind: AccountKind::OtherAllowlisted {
                handle: "example_handle".to_string(),
            },
        };
        assert!(!account.is_cosante());
    }
}
