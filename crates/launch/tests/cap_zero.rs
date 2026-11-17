//! FP-25-named test: cap 0 denies mainnet create.

use launch::{cap, LaunchError};
use std::path::PathBuf;

#[test]
fn cap_zero_denies_mainnet_create() {
    let policy = policy::Policy {
        mode: types::Mode::Live,
        kill_switch_path: PathBuf::from("/tmp/does-not-matter"),
        caps: policy::Caps::conservative_default(), // max_launches_per_day defaults to 0
        venues: Default::default(),
        budget: Default::default(),
        flags: Default::default(),
        quotas: Default::default(),
        votes: Default::default(),
    };
    assert_eq!(policy.caps.max_launches_per_day, 0);

    let err = cap::check_launch_cap(&policy, 0).unwrap_err();
    assert!(matches!(err, LaunchError::CapExceeded { .. }));
}
