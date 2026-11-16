//! Library unkill is feature-gated and not linked into MCP.
//!
//! `cargo test -p kill` (default features — the configuration every
//! other crate in this workspace, including the future `mcp_server`,
//! `agents_runtime`, and `signer` crates, links against) compiles this
//! file with the `owner-unkill` feature *off*. In that configuration:
//!
//! - [`kill::FileKillSwitch`] has no `untrip` method at all (it is
//!   defined in an `impl` block gated with `#[cfg(feature =
//!   "owner-unkill")]` in `src/lib.rs`), so no code anywhere in this
//!   crate's dependents can call it, agent or not.
//! - The [`kill::KillSwitch`] trait — the one type any sender actually
//!   holds (`&dyn KillSwitch`) — never had a clear/untrip method on it
//!   in the first place, independent of any feature flag.
//!
//! This file proves the *behavior* that absence is supposed to
//! guarantee: once tripped, nothing reachable through the public API
//! under default features can clear it, across repeated checks and
//! fresh switch instances.
//!
//! A second block, compiled only when `--features owner-unkill` is
//! passed, proves the escape hatch the owner actually uses still works
//! when deliberately opted into — so this file also doubles as
//! `tests/owner_unkill_feature.rs`'s coverage without a second file.

use kill::{FileKillSwitch, KillFilePath, KillSource, KillSwitch, OwnerTrip};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-kill-agents-cannot-unkill-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn a_trip_stays_tripped_with_no_untrip_call_available() {
    let path = unique_temp_path("stays-tripped");
    let switch = FileKillSwitch::new(KillFilePath::new(path.clone()));

    switch
        .trip(OwnerTrip(Some("policy breach simulation".into())).into_reason())
        .expect("trip succeeds");

    // There is no line of code this test (or any caller using only the
    // public API under default features) can write here to clear the
    // trip — `FileKillSwitch::untrip` does not exist in this build, and
    // `KillSwitch` (the trait every sender holds) never declared one.
    // Re-checking several times, including through a fresh instance,
    // confirms the trip is durable, not just momentarily true.
    for _ in 0..3 {
        assert!(switch.is_tripped().expect("state is readable"));
    }
    let fresh = FileKillSwitch::new(KillFilePath::new(path.clone()));
    assert!(fresh.is_tripped().expect("state is readable"));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn trip_through_the_trait_object_an_agent_would_hold_offers_no_clear_method() {
    // Agent-facing code (the future `signer`/`mcp_server` crates) should
    // only ever hold `&dyn KillSwitch`, not the concrete
    // `FileKillSwitch`. Going through the trait object makes the point
    // directly: the only methods available are `state`, `trip`, and
    // `is_tripped` — there is nothing to call to clear a trip.
    let path = unique_temp_path("trait-object");
    let concrete = FileKillSwitch::new(KillFilePath::new(path.clone()));
    let switch: &dyn KillSwitch = &concrete;

    switch
        .trip(OwnerTrip(None).into_reason())
        .expect("trip succeeds");
    assert!(switch.is_tripped().expect("state is readable"));

    let _ = std::fs::remove_file(&path);
}

#[cfg(feature = "owner-unkill")]
mod owner_unkill_feature {
    //! Compiled only with `cargo test -p kill --features owner-unkill`
    //! — the owner's own deliberate escape hatch, never the default
    //! build any agent/MCP binary links against.

    use super::*;

    #[test]
    fn owner_unkill_feature_actually_clears_a_trip() {
        let path = unique_temp_path("owner-unkill-works");
        let switch = FileKillSwitch::new(KillFilePath::new(path.clone()));

        switch
            .trip(OwnerTrip(Some("owner testing the escape hatch".into())).into_reason())
            .expect("trip succeeds");
        assert!(switch.is_tripped().expect("state is readable"));

        switch.untrip().expect("owner-unkill clears the trip");
        assert!(!switch.is_tripped().expect("state is readable"));

        let _ = std::fs::remove_file(&path);
    }
}
