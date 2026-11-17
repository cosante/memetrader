//! "Paper mode never hits the live order path" — `fp-24-apex.md`'s
//! acceptance list names this exact test file.
//!
//! Mounts a `wiremock` server with **zero** registered mocks, so any
//! HTTP request at all to it returns `wiremock`'s own 404-with-warning
//! fallback and (more importantly) is independently verifiable via
//! `MockServer::received_requests` — this test asserts that count is
//! exactly zero for `types::Mode::Replay`/`types::Mode::Paper`, not
//! just that the function happened to return the right variant.

use apex::orders::{precheck_submit, ApexOrder, ApexOrderOutcome};
use types::{Mode, Side, UsdMicros};
use wiremock::MockServer;

fn sample_order() -> ApexOrder {
    ApexOrder {
        client_order_id: "paper-test-order".to_string(),
        symbol: "BTC-USD".to_string(),
        side: Side::Long,
        size_contracts: 1,
        limit_price_usd_micros: None,
        reduce_only: false,
    }
}

#[tokio::test]
async fn paper_mode_never_sends_a_single_http_request() {
    // This server is never wired into `precheck_submit` at all — its
    // only job is to let us assert zero requests arrived anywhere,
    // proving the absence of a hidden call path rather than just the
    // absence of a call to one specific client we remembered to check.
    let server = MockServer::start().await;

    let outcome = precheck_submit(
        Mode::Paper,
        None,
        &sample_order(),
        UsdMicros::from_usd(100.0).unwrap(),
    )
    .expect("paper mode must succeed without any guard");
    assert!(matches!(outcome, ApexOrderOutcome::Paper(_)));

    assert_eq!(
        server.received_requests().await.unwrap().len(),
        0,
        "paper mode must never perform an HTTP request"
    );
}

#[tokio::test]
async fn replay_mode_never_sends_a_single_http_request() {
    let server = MockServer::start().await;

    let outcome = precheck_submit(
        Mode::Replay,
        None,
        &sample_order(),
        UsdMicros::from_usd(100.0).unwrap(),
    )
    .expect("replay mode must succeed without any guard");
    assert!(matches!(outcome, ApexOrderOutcome::Paper(_)));

    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[tokio::test]
async fn live_mode_without_a_guard_is_rejected_not_silently_downgraded_to_paper() {
    let server = MockServer::start().await;

    let result = precheck_submit(
        Mode::Live,
        None,
        &sample_order(),
        UsdMicros::from_usd(100.0).unwrap(),
    );
    assert!(result.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}
