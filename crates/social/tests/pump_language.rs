//! FP-27-named test: coordinated-buy language fails.

use social::cosante::lint_cosante_draft;

#[test]
fn coordinated_buy_language_fails() {
    for phrase in [
        "buy now before it's too late",
        "lets all ape in together",
        "we all buy at 3pm sharp",
        "coordinated buy starting now",
    ] {
        let report = lint_cosante_draft(phrase);
        assert!(!report.passed(), "{phrase:?} should have been caught");
        assert!(report.hits.iter().any(|h| h.rule == "pump_language"));
    }
}

#[test]
fn an_ordinary_bullish_opinion_without_coordination_passes() {
    let report = lint_cosante_draft("I think this chart looks constructive");
    assert!(report.passed());
}
