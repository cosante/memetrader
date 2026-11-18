//! FP-38 acceptance test: "A kill trip writes a notice."
//!
//! Trips a real `kill::FileKillSwitch` (its own file, on disk, checked
//! fresh — the same object every sender in the workspace uses), then
//! hands the real `kill::Trip` it returns to a real `notify::DefaultNotifier`
//! acting as a `kill::notify::TripObserver`. Asserts a real notice file
//! landed in the notices directory and decodes back to a `KillTrip`
//! notice carrying the same reason.

use kill::notify::TripObserver;
use kill::{FileKillSwitch, KillReason, KillSource, KillSwitch, OwnerTrip};
use notify::{DefaultNotifier, Notice, NoticeKind};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-notify-it-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[test]
fn a_kill_trip_writes_a_notice() {
    let kill_path = unique_temp_path("kill-file");
    let notices_dir = unique_temp_path("notices-dir");

    let switch = FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()));
    assert!(!switch.is_tripped().unwrap(), "fresh switch starts clear");

    let notifier = DefaultNotifier::new(
        notify::file::NoticeDir::new(notices_dir.clone()),
        notify::email::EmailConfig::default(),
        notify::filters::RepeatFilter::conservative_default(),
    );

    // The real trip: a real file is written by `kill` itself.
    let trip = switch
        .trip(OwnerTrip(Some("integration test trip".to_string())).into_reason())
        .unwrap();
    assert!(switch.is_tripped().unwrap());

    // The seam `kill::notify::TripObserver` exists for: hand the real
    // `Trip` this process just produced to our real notifier.
    notifier.on_trip(&trip);

    let entries: Vec<_> = std::fs::read_dir(&notices_dir)
        .expect("notices dir should exist after a trip")
        .collect();
    assert_eq!(entries.len(), 1, "exactly one notice file should exist");

    let path = entries[0].as_ref().unwrap().path();
    let bytes = std::fs::read(&path).unwrap();
    let notice: Notice = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(notice.kind, NoticeKind::KillTrip);
    assert_eq!(notice.mode, Some(types::Mode::Paper));
    match &trip.reason {
        KillReason::OwnerManual { note } => {
            assert!(notice.body.contains(note.as_deref().unwrap()));
        }
        other => panic!("unexpected reason variant in test fixture: {other:?}"),
    }

    let _ = std::fs::remove_file(&kill_path);
    let _ = std::fs::remove_dir_all(&notices_dir);
}
