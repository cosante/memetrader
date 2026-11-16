//! Policy without a kill-switch path is invalid.

use policy::{FileSource, Policy, PolicyError, PolicySource};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-policy-missing-kill-path-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn a_policy_file_with_no_kill_switch_path_field_fails_to_load() {
    let path = unique_temp_path("field-absent");
    // No `kill_switch_path` key at all — `toml` fails to deserialize
    // `Policy` (the field has no `#[serde(default)]`), surfaced as a
    // `PolicyError::Parse`.
    std::fs::write(&path, "mode = \"paper\"\n").unwrap();

    let result = FileSource::new(&path).load();
    assert!(matches!(result, Err(PolicyError::Parse(_))));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_policy_file_with_an_empty_kill_switch_path_fails_validation() {
    let path = unique_temp_path("field-empty");
    // The field is present (so TOML parsing succeeds) but empty — this
    // crate's own `Policy::validate` is the thing that catches it.
    std::fs::write(&path, "kill_switch_path = \"\"\n").unwrap();

    let result = FileSource::new(&path).load();
    assert!(matches!(
        result,
        Err(PolicyError::MissingNonNegotiable("kill_switch_path"))
    ));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn constructing_a_policy_directly_with_an_empty_path_also_fails_validate() {
    // Belt-and-suspenders: the non-negotiable is enforced by
    // `Policy::validate` itself, not only by the file-loading path, so
    // any future loader (not just `FileSource`) gets it for free.
    let policy = Policy {
        mode: types::Mode::Paper,
        kill_switch_path: std::path::PathBuf::new(),
        caps: policy::Caps::conservative_default(),
        venues: policy::VenueAllowlist::default(),
        budget: policy::Budget::default(),
        flags: policy::MonetizationFlags::default(),
        quotas: policy::QuotaTable::default(),
        votes: policy::VoteThresholds::default(),
    };
    assert!(matches!(
        policy.validate(),
        Err(PolicyError::MissingNonNegotiable("kill_switch_path"))
    ));
}
