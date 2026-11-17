//! FP-27-named test: product names fail the Cosante linter.

use social::cosante::lint_cosante_draft;

#[test]
fn every_other_product_name_fails_the_cosante_linter() {
    for product in [
        "memetrader",
    ] {
        let body = format!("you should also try {product} for this");
        let report = lint_cosante_draft(&body);
        assert!(!report.passed(), "{product} should have been caught");
        assert!(report
            .hits
            .iter()
            .any(|h| h.rule == "other_product_mention"));
    }
}

#[test]
fn a_draft_naming_no_product_passes() {
    let report = lint_cosante_draft("holder concentration on this one looks rough");
    assert!(report.passed());
}
