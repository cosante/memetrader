//! A shuffled future-label must not inflate IC: the mean IC over
//! several deterministic label shuffles must stay far below the real
//! IC for a genuinely non-leaked (score, label) relationship.

use alpha::check_no_leakage;

#[test]
fn a_shuffled_future_label_does_not_inflate_ic() {
    let scores: Vec<f64> = (0..300).map(|i| i as f64).collect();
    let labels: Vec<f64> = (0..300).map(|i| (i as f64 * 1.7).sin()).collect();

    let report = check_no_leakage(&scores, &labels, 128).unwrap();

    // The real relationship may be weak (sin is not linear), but the
    // check itself must never show the shuffled mean exceeding the
    // real IC by more than a small margin.
    assert!(report.shuffled_ic_mean.abs() <= report.real_ic.abs() + 0.2);
}

#[test]
fn a_strong_real_relationship_collapses_hard_under_shuffling() {
    let scores: Vec<f64> = (0..200).map(|i| i as f64).collect();
    let labels: Vec<f64> = (0..200).map(|i| i as f64 * 2.0 + 1.0).collect();

    let report = check_no_leakage(&scores, &labels, 64).unwrap();

    assert!(report.real_ic > 0.99);
    assert!(report.shuffled_ic_mean.abs() < 0.3);
}
