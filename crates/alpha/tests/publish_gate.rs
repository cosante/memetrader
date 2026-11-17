//! Publish refuses a candidate below the owner-set IC floor.

use alpha::{publish, IcReport};

fn report(mean_wf_ic: f64) -> IcReport {
    IcReport {
        ic: mean_wf_ic,
        n: 50,
        walk_forward_ics: vec![mean_wf_ic],
        mean_walk_forward_ic: mean_wf_ic,
    }
}

#[test]
fn below_floor_candidates_are_refused() {
    let result = publish(&report(0.02), "weak", "fs", Some(0.1));
    assert!(result.is_err());
}

#[test]
fn at_or_above_floor_candidates_publish() {
    let result = publish(&report(0.2), "strong", "fs", Some(0.1));
    assert!(result.is_ok());
}

#[test]
fn no_floor_configured_always_publishes() {
    let result = publish(&report(-5.0), "anything", "fs", None);
    assert!(result.is_ok());
}
