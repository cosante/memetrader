//! FP-25-named test: Believe fee conflict is documented, not averaged.

use launch::compare;

#[test]
fn believe_fee_conflict_is_documented_not_averaged() {
    let pads = compare::load().unwrap();
    let rates = compare::conflicting_rates(&pads, "believe");

    assert_eq!(
        rates.len(),
        2,
        "both conflicting sourced figures must survive, not be merged"
    );

    let values: Vec<u16> = rates.iter().map(|(bps, _, _)| *bps).collect();
    assert!(values.contains(&100));
    assert!(values.contains(&200));

    // The averaged figure (150) must never appear as if it were a real
    // sourced data point.
    assert!(!values.contains(&150));

    for (_, source_url, as_of) in &rates {
        assert!(!source_url.is_empty());
        assert!(!as_of.is_empty());
    }
}
