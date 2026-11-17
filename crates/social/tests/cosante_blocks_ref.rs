//! FP-27-named test: a referral URL fails the Cosante linter.

use social::cosante::lint_cosante_draft;

#[test]
fn a_referral_url_fails_the_cosante_linter() {
    let report = lint_cosante_draft("great entry here https://example.invalid/swap?ref=cosante1");
    assert!(!report.passed());
    assert!(report.hits.iter().any(|h| h.rule == "referral_url"));
}

#[test]
fn a_plain_source_link_with_no_ref_param_still_passes() {
    let report = lint_cosante_draft("source: https://example.invalid/docs/fees");
    assert!(report.passed());
}
