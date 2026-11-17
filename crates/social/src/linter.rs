//! Phrase and URL linter for the independence and no-pump rules. A
//! generic engine (`PhraseUrlLinter`); `cosante.rs` configures one
//! specific instance with Cosante's own forbidden lists.

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

/// One rule hit: which rule fired, and the exact substring that
/// matched (never the whole body — keeps a lint report small and
/// specific). `rule` is `&'static str` (every rule name is a literal
/// defined in this crate), so this type is `Serialize` only, never
/// `Deserialize` — nothing in this crate needs to deserialize a lint
/// report back from JSON, only report one out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LintHit {
    pub rule: &'static str,
    pub matched: String,
}

/// Every hit a draft produced. Empty means the draft passed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LintReport {
    pub hits: Vec<LintHit>,
}

impl LintReport {
    pub fn passed(&self) -> bool {
        self.hits.is_empty()
    }
}

/// Implemented by [`PhraseUrlLinter`]. Kept as a trait (per FP-27's
/// own "Key traits": `IndependenceLinter`) so a future per-account
/// configuration could plug in a different engine without this
/// crate's callers changing.
pub trait IndependenceLinter {
    fn lint(&self, body: &str) -> LintReport;
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https?://\S+").expect("static url regex is valid"))
}

/// A configurable phrase/URL-param linter. Case-insensitive
/// substring matching for phrases (fast, deliberately simple — a
/// false positive here just means a draft needs a human rewrite, not
/// a real failure); a real URL regex plus a query-param check for the
/// referral-link rule.
#[derive(Debug, Clone)]
pub struct PhraseUrlLinter {
    /// (rule name, phrase) pairs; a hit records the phrase that matched.
    pub forbidden_phrases: Vec<(&'static str, &'static str)>,
    /// Query-param keys that make any URL in the body a referral link.
    pub forbidden_ref_params: Vec<&'static str>,
}

impl IndependenceLinter for PhraseUrlLinter {
    fn lint(&self, body: &str) -> LintReport {
        let lowered = body.to_ascii_lowercase();
        let mut hits = Vec::new();

        for (rule, phrase) in &self.forbidden_phrases {
            if lowered.contains(&phrase.to_ascii_lowercase()) {
                hits.push(LintHit {
                    rule,
                    matched: (*phrase).to_string(),
                });
            }
        }

        for url_match in url_regex().find_iter(body) {
            let url = url_match.as_str().to_ascii_lowercase();
            for param in &self.forbidden_ref_params {
                let needle = format!("{param}=");
                if url.contains(&needle) {
                    hits.push(LintHit {
                        rule: "referral_url",
                        matched: url_match.as_str().to_string(),
                    });
                }
            }
        }

        LintReport { hits }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linter() -> PhraseUrlLinter {
        PhraseUrlLinter {
            forbidden_phrases: vec![("pump_language", "buy now")],
            forbidden_ref_params: vec!["ref"],
        }
    }

    #[test]
    fn a_clean_body_passes() {
        let report = linter().lint("just watching the chart, no calls today");
        assert!(report.passed());
    }

    #[test]
    fn a_forbidden_phrase_is_caught_case_insensitively() {
        let report = linter().lint("everyone BUY NOW before it moons");
        assert!(!report.passed());
        assert_eq!(report.hits[0].rule, "pump_language");
    }

    #[test]
    fn a_referral_url_is_caught() {
        let report = linter().lint("check this out https://example.invalid/?ref=abc123");
        assert!(!report.passed());
        assert_eq!(report.hits[0].rule, "referral_url");
    }

    #[test]
    fn a_plain_url_with_no_ref_param_passes() {
        let report = linter().lint("source: https://example.invalid/docs");
        assert!(report.passed());
    }
}
