//! Owner-supplied deny substrings: extra terms to scrub from logs that are
//! not secrets themselves (wallet nicknames, strategy codenames, internal
//! hostnames) but that the owner does not want to leave the process.

use crate::Redactor;

/// A small, owner-editable list of exact substrings to redact in addition
/// to the crate's built-in [`crate::PatternSet`]. None of these are
/// expected to be secret material on their own — see [`crate::Sensitive`]
/// and [`crate::PatternSet`] for the real key/seed/passphrase defenses.
#[derive(Debug, Clone, Default)]
pub struct RedactConfig {
    deny_substrings: Vec<String>,
}

impl RedactConfig {
    /// An empty config: only the built-in patterns apply.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a config from an existing list of deny substrings.
    pub fn with_deny_substrings(substrings: impl IntoIterator<Item = String>) -> Self {
        Self {
            deny_substrings: substrings.into_iter().filter(|s| !s.is_empty()).collect(),
        }
    }

    /// Add one more substring to redact. Empty strings are ignored (an
    /// empty needle would match everywhere and corrupt log output).
    pub fn deny(&mut self, substring: impl Into<String>) -> &mut Self {
        let substring = substring.into();
        if !substring.is_empty() {
            self.deny_substrings.push(substring);
        }
        self
    }

    /// The configured deny list, in insertion order.
    pub fn deny_substrings(&self) -> &[String] {
        &self.deny_substrings
    }
}

impl Redactor for RedactConfig {
    fn redact(&self, input: &str) -> String {
        let mut out = input.to_string();
        for needle in &self.deny_substrings {
            out = out.replace(needle.as_str(), "[REDACTED:custom]");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_configured_substring() {
        let mut config = RedactConfig::new();
        config.deny("wallet-nickname-sunfish");

        let out = config.redact("trading from wallet-nickname-sunfish today");
        assert!(!out.contains("wallet-nickname-sunfish"));
        assert!(out.contains("[REDACTED:custom]"));
    }

    #[test]
    fn empty_needle_is_ignored() {
        let mut config = RedactConfig::new();
        config.deny("");
        assert!(config.deny_substrings().is_empty());
    }

    #[test]
    fn leaves_unrelated_text_untouched() {
        let config = RedactConfig::new();
        let out = config.redact("nothing sensitive here");
        assert_eq!(out, "nothing sensitive here");
    }
}
