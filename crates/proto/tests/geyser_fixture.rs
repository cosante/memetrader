//! Integration-level test proving a frozen geyser-shaped frame converts
//! without panicking, through the crate's public API, matching FP-09's
//! named `tests/geyser_fixture.rs`.

use proto::geyser_extra_to_account_snapshot;
use proto::vendor::yellowstone::extras::GeyserAccountExtra;

/// A frozen fixture shaped like one `GeyserAccountExtra` frame (a rent-
/// exempt SPL mint-sized account, non-zero slot and lamports, 165-byte
/// payload — the classic SPL token-mint account length). Frozen here so
/// a future change to this crate's conversion logic can't silently
/// change what "doesn't panic" means out from under this test.
fn frozen_frame() -> GeyserAccountExtra {
    GeyserAccountExtra {
        pubkey: "11111111111111111111111111111111".to_string(),
        slot: 123_456_789,
        lamports: 2_039_280,
        data: vec![0u8; 165],
        observed_at_unix_ms: 1_795_000_000_000,
    }
}

#[test]
fn frozen_geyser_frame_converts_without_panic() {
    let snapshot =
        geyser_extra_to_account_snapshot(&frozen_frame()).expect("well-formed frame converts");

    assert_eq!(snapshot.slot, 123_456_789);
    assert_eq!(snapshot.lamports, 2_039_280);
    assert_eq!(snapshot.data_len, 165);
}

#[test]
fn frame_with_empty_data_converts_without_panic() {
    let mut frame = frozen_frame();
    frame.data.clear();

    let snapshot = geyser_extra_to_account_snapshot(&frame).expect("empty data is still valid");
    assert_eq!(snapshot.data_len, 0);
}

#[test]
fn frame_with_malformed_pubkey_errors_without_panic() {
    let mut frame = frozen_frame();
    frame.pubkey = "not-a-real-pubkey".to_string();

    let result = geyser_extra_to_account_snapshot(&frame);
    assert!(result.is_err());
}

#[test]
fn frame_with_empty_pubkey_errors_without_panic() {
    let mut frame = frozen_frame();
    frame.pubkey.clear();

    let result = geyser_extra_to_account_snapshot(&frame);
    assert!(result.is_err());
}
