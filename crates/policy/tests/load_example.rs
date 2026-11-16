//! Example policy parses.

use policy::{FileSource, PolicySnapshot, PolicySource};
use types::Mode;

#[test]
fn config_example_toml_loads_and_validates() {
    let example_path = concat!(env!("CARGO_MANIFEST_DIR"), "/config.example.toml");
    let policy = FileSource::new(example_path)
        .load()
        .expect("config.example.toml should load as a valid Policy");

    assert_eq!(policy.mode, Mode::Paper);
    assert_eq!(
        policy.kill_switch_path,
        std::path::PathBuf::from("data/KILL")
    );
    assert_eq!(policy.caps.max_open_positions, 3);
    assert_eq!(policy.caps.max_launches_per_day, 0);
    assert!(policy.venues.permits_venue(types::Venue::Pump));
    assert!(policy.venues.permits_venue(types::Venue::Jupiter));
    assert!(!policy.venues.permits_venue(types::Venue::ApexOmni));
    assert!(policy.flags.research_tools_enabled);
    assert!(!policy.flags.public_token_launch_enabled);
    assert_eq!(
        policy
            .quotas
            .for_agent(&types::AgentId::ClaudeCode)
            .max_trades_per_day,
        20
    );
    assert_eq!(policy.votes.required_votes_for_launch, 2);

    // `PolicySnapshot::public_view` should build cleanly from it too.
    let view = policy.public_view(true);
    assert!(view.kill_switch_engaged);
    assert!(view.public_facing_lines_enabled.is_empty());
}
