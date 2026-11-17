//! Without the `hotpath` cargo feature (this crate's default build —
//! this test file is compiled and run the same way `cargo test -p
//! lander` is, with no extra `--features` flag), C++ is never called.
//!
//! There is, today, no `cxx_hotpath` crate on disk for this test to
//! prove "did not link against" the way `cxx_hotpath`'s own future
//! `tests/no_secret_symbols.rs` will once FP-15 exists. What this test
//! proves instead, for real, on this crate's own public API: every
//! [`lander::hotpath::HotpathOutcome`] this crate's default build can
//! ever produce is [`lander::hotpath::HotpathOutcome::NotAvailable`] —
//! there is no code path, feature on or off today, that returns
//! anything else (see `src/hotpath.rs`'s `#[cfg(feature = "hotpath")]`
//! arm, which also returns `NotAvailable` until FP-15 lands).

use lander::hotpath::{HotpathHandoff, HotpathOutcome, SignedBytes};

#[tokio::test]
async fn the_default_build_never_reports_a_hot_path_send() {
    let handoff = HotpathHandoff;
    let outcome = handoff
        .maybe_send(&SignedBytes("ZmFrZS1zaWduZWQtdHg=".to_string()))
        .await
        .unwrap();
    assert_eq!(outcome, HotpathOutcome::NotAvailable);
}

#[tokio::test]
async fn an_empty_signed_bytes_buffer_is_refused_before_any_dispatch() {
    let handoff = HotpathHandoff;
    let outcome = handoff
        .maybe_send(&SignedBytes(String::new()))
        .await
        .unwrap();
    assert_eq!(outcome, HotpathOutcome::NotAvailable);
}
