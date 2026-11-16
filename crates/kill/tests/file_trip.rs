//! Presence of the kill trip file denies new sends: any caller checking
//! `KillSwitch::is_tripped` against the same path sees `true` the
//! moment the file exists, with no other state to synchronize.

use kill::{FileKillSwitch, KillFilePath, KillSource, KillSwitch, OwnerTrip};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-kill-file-trip-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn no_file_means_not_tripped() {
    let path = unique_temp_path("absent");
    let switch = FileKillSwitch::new(KillFilePath::new(path));
    assert!(!switch.is_tripped().expect("state is readable"));
}

#[test]
fn an_existing_trip_file_means_tripped() {
    let path = unique_temp_path("present");
    let switch = FileKillSwitch::new(KillFilePath::new(path.clone()));

    switch
        .trip(OwnerTrip(Some("simulated owner trip".into())).into_reason())
        .expect("trip succeeds");

    assert!(path.exists(), "trip() must leave a file on disk");
    assert!(switch.is_tripped().expect("state is readable"));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_fresh_switch_instance_against_the_same_path_also_sees_the_trip() {
    let path = unique_temp_path("fresh-instance-sees-trip");
    let first = FileKillSwitch::new(KillFilePath::new(path.clone()));
    first
        .trip(OwnerTrip(None).into_reason())
        .expect("trip succeeds");

    // A brand new `FileKillSwitch` value, as a different process (e.g.
    // `lander` checking before a send) would construct, must see the
    // same trip purely from the file on disk — no shared in-memory
    // state exists between `first` and `second`.
    let second = FileKillSwitch::new(KillFilePath::new(path.clone()));
    assert!(second.is_tripped().expect("state is readable"));

    let _ = std::fs::remove_file(&path);
}
