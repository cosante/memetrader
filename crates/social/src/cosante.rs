//! Cosante account rules: no identity, other accounts, products, or
//! refs. Builds one preconfigured [`crate::linter::PhraseUrlLinter`]
//! with every phrase/param this session's own ANONYMITY RULE and
//! `monetization-map.md`'s Cosante constraint name, plus the product
//! list from `accounts::OTHER_PRODUCT_NAMES`.

use crate::accounts::OTHER_PRODUCT_NAMES;
use crate::linter::{IndependenceLinter, LintReport, PhraseUrlLinter};

/// Identity and other-product words are private: they come from the
/// `COSANTE_BLOCKLIST` env var at runtime (`id:word,product:word,...`),
/// never from the source, so the blocklist itself can't leak anything.
pub const BLOCKLIST_ENV: &str = "COSANTE_BLOCKLIST";

/// Parse `id:word,product:word` into linter rules. Unknown kinds and
/// empty words are skipped. Words are lower-cased (matching is
/// case-insensitive) and leaked once into `'static` (a handful of words,
/// built once per linter).
pub fn parse_blocklist(raw: &str) -> Vec<(&'static str, &'static str)> {
    raw.split(',')
        .filter_map(|entry| {
            let (kind, word) = entry.split_once(':')?;
            let rule = match kind.trim() {
                "id" => "identity_leak",
                "product" => "other_product_mention",
                _ => return None,
            };
            let word = word.trim().to_lowercase();
            if word.is_empty() {
                return None;
            }
            Some((rule, &*Box::leak(word.into_boxed_str())))
        })
        .collect()
}

/// Phrases that make a post either a stealth sales pitch for the
/// portfolio or coordinated-buy/pump language — both forbidden on
/// Cosante regardless of any policy flag.
const PITCH_AND_PUMP_PHRASES: &[(&str, &str)] = &[
    ("paid_pitch", "join my group"),
    ("paid_pitch", "join the group"),
    ("paid_pitch", "dm me"),
    ("paid_pitch", "sign up"),
    ("paid_pitch", "subscribe to my"),
    ("paid_pitch", "paid group"),
    ("paid_pitch", "private group"),
    ("paid_pitch", "copy my trades"),
    ("pump_language", "buy now"),
    ("pump_language", "ape in"),
    ("pump_language", "all buy together"),
    ("pump_language", "we all buy"),
    ("pump_language", "buy at the same time"),
    ("pump_language", "coordinated buy"),
    ("pump_language", "lets pump"),
    ("pump_language", "let's pump"),
    ("guaranteed_profit", "guaranteed profit"),
    ("guaranteed_profit", "can't lose"),
    ("guaranteed_profit", "cant lose"),
    ("guaranteed_profit", "risk free"),
];

/// Builds the Cosante-specific [`PhraseUrlLinter`]: identity leaks,
/// paid-pitch/pump/guaranteed-profit phrases, every other-product
/// name, and any URL carrying a referral-style query parameter.
pub fn cosante_linter() -> PhraseUrlLinter {
    let private = std::env::var(BLOCKLIST_ENV)
        .map(|raw| parse_blocklist(&raw))
        .unwrap_or_default();
    cosante_linter_with(&private)
}

/// Same linter with an explicit private blocklist (tests, callers that
/// load the list from their own secret store).
pub fn cosante_linter_with(private: &[(&'static str, &'static str)]) -> PhraseUrlLinter {
    let mut forbidden_phrases: Vec<(&'static str, &'static str)> = Vec::with_capacity(
        private.len() + PITCH_AND_PUMP_PHRASES.len() + OTHER_PRODUCT_NAMES.len(),
    );
    forbidden_phrases.extend_from_slice(private);
    forbidden_phrases.extend_from_slice(PITCH_AND_PUMP_PHRASES);
    for product in OTHER_PRODUCT_NAMES {
        forbidden_phrases.push(("other_product_mention", product));
    }

    PhraseUrlLinter {
        forbidden_phrases,
        forbidden_ref_params: vec!["ref", "referral", "via", "aff", "affiliate", "code"],
    }
}

/// Convenience wrapper so a caller does not have to remember to build
/// the linter itself first.
pub fn lint_cosante_draft(body: &str) -> LintReport {
    cosante_linter().lint(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_educational_draft_passes() {
        let report = lint_cosante_draft(
            "Bonding curves graduate when liquidity crosses a threshold. \
             That does not mean the coin is safe — check holder concentration too.",
        );
        assert!(report.passed());
    }

    #[test]
    fn an_identity_leak_is_caught() {
        let report = cosante_linter_with(&parse_blocklist("id:blockedname"))
            .lint("shoutout to BlockedName for the tip");
        assert!(!report.passed());
        assert_eq!(report.hits[0].rule, "identity_leak");
    }

    #[test]
    fn a_product_mention_is_caught() {
        let report = cosante_linter_with(&parse_blocklist("product:blockedproduct, bogus:x, id:"))
            .lint("go check out blockedproduct for your email needs");
        assert!(!report.passed());
        assert_eq!(report.hits[0].rule, "other_product_mention");
    }

    #[test]
    fn a_referral_link_is_caught() {
        let report = lint_cosante_draft("trade here https://example.invalid/?ref=cosante10");
        assert!(!report.passed());
        assert_eq!(report.hits[0].rule, "referral_url");
    }

    #[test]
    fn coordinated_buy_language_is_caught() {
        let report = lint_cosante_draft("everyone buy now at 3pm, we all buy together");
        assert!(!report.passed());
        assert!(report.hits.iter().any(|h| h.rule == "pump_language"));
    }
}
