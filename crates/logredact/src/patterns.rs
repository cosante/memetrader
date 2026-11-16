//! Built-in regex patterns that catch key-, seed-, passphrase- and
//! zk-material-shaped text in any log line, regardless of whether the
//! value was ever wrapped in [`crate::Sensitive`].
//!
//! These patterns are deliberately keyword-anchored rather than
//! "redact every base58 blob": a bare public key or transaction signature
//! must stay readable in logs (see `tests/allows_pubkeys.rs`), so the
//! base58-shaped pattern only fires when a `secret`/`keypair`/`private`
//! keyword sits directly in front of it.

use crate::Redactor;
use regex::Regex;
use std::sync::OnceLock;

/// One named regex applied to every log line. The name shows up in the
/// `[REDACTED:<name>]` placeholder left in its place, so an operator can
/// tell which rule fired without ever seeing the real value.
struct NamedPattern {
    name: &'static str,
    regex: Regex,
}

/// The compiled set of built-in patterns. Construct with [`PatternSet::builtin`].
pub struct PatternSet {
    patterns: Vec<NamedPattern>,
}

impl PatternSet {
    /// The crate's built-in pattern set, compiled once and shared for the
    /// life of the process.
    pub fn builtin() -> &'static PatternSet {
        static SET: OnceLock<PatternSet> = OnceLock::new();
        SET.get_or_init(PatternSet::build_builtin)
    }

    fn build_builtin() -> PatternSet {
        // (name, pattern). Checked in this order; each pattern only ever
        // rewrites the text it itself matched, so order only matters when
        // one pattern's keyword would otherwise be consumed by another
        // (seed/mnemonic phrases are handled before nothing else could
        // touch their keyword).
        let specs: &[(&str, &str)] = &[
            // PEM-style private key blocks, e.g. `-----BEGIN RSA PRIVATE KEY-----`.
            ("pem_private_key", r"-----BEGIN[A-Z ]*PRIVATE KEY-----"),
            // bip39-style seed/mnemonic phrase: a "seed"/"mnemonic" keyword
            // followed by 12-24 lowercase words. Matched before the
            // single-token keyword pattern below so the whole phrase, not
            // just its first word, is removed.
            (
                "zk_seed_phrase",
                r"(?i)\b(seed|mnemonic)\b\s*[:=]?\s*((?:[a-z]+\s+){11,23}[a-z]+)\b",
            ),
            // A base58 blob directly preceded by a secret/keypair/private
            // keyword. Plain pubkeys and signatures with no such keyword
            // in front are left alone.
            (
                "base58_secret",
                r"(?i)\b(secret|keypair|private)[a-z_]*\s*[:=]\s*[1-9A-HJ-NP-Za-km-z]{64,}\b",
            ),
            // `private_key=...`, `secret_key: ...`, `passphrase=...`, and
            // similar single-token keyword/value pairs.
            (
                "keyword_value",
                r"(?i)\b(private|secret|passphrase)[a-z_]*\s*[:=]\s*\S+",
            ),
            // OpenAI-style `sk-` secret tokens.
            ("sk_token", r"\bsk-[A-Za-z0-9_-]{10,}\b"),
            // Project venue credentials of the form `APEX-<token>`.
            ("apex_token", r"(?i)\bAPEX-[A-Za-z0-9_-]{8,}\b"),
        ];

        let patterns = specs
            .iter()
            .map(|(name, pattern)| NamedPattern {
                name,
                regex: Regex::new(pattern).expect("builtin logredact pattern must compile"),
            })
            .collect();

        PatternSet { patterns }
    }
}

impl Redactor for PatternSet {
    fn redact(&self, input: &str) -> String {
        let mut out = input.to_string();
        for pattern in &self.patterns {
            let replacement = format!("[REDACTED:{}]", pattern.name);
            out = pattern
                .regex
                .replace_all(&out, replacement.as_str())
                .into_owned();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_keyword_value_pairs() {
        let set = PatternSet::builtin();
        let out = set.redact("private_key=AAAABBBBCCCCDDDD");
        assert!(!out.contains("AAAABBBBCCCCDDDD"));
    }

    #[test]
    fn leaves_bare_pubkey_field_untouched() {
        let set = PatternSet::builtin();
        let pubkey = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin";
        let out = set.redact(&format!("mint={pubkey}"));
        assert!(out.contains(pubkey));
    }

    #[test]
    fn redacts_sk_tokens() {
        let set = PatternSet::builtin();
        let out = set.redact("token sk-FAKEnotarealtoken1234567890");
        assert!(!out.contains("FAKEnotarealtoken1234567890"));
    }
}
