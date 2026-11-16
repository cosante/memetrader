//! With grpc disabled, WSS path is selected.
//!
//! This workspace's own `ingest` default build never compiles the `grpc`
//! feature in (see `Cargo.toml`), so even a fully-configured gRPC
//! endpoint must never be chosen over a configured WSS endpoint in a
//! default build — and with neither transport configured, the poller is
//! the last resort.

use ingest::{select_transport, IngestConfig, ProgramWatch, SelectedTransport, Subscription};
use types::Venue;

fn subscription() -> Subscription {
    Subscription::new(
        [ProgramWatch {
            program_id: "P1".to_string(),
            venue: Venue::Pump,
        }],
        [],
        [],
    )
}

#[test]
#[cfg(not(feature = "grpc"))]
fn a_configured_grpc_endpoint_is_ignored_when_the_grpc_feature_is_off() {
    let config = IngestConfig::new(subscription())
        .with_grpc_endpoint("https://paid-geyser.example.invalid:443")
        .with_ws_url("wss://free.example.invalid/ws");

    // Without `--features grpc`, `grpc_endpoint` is configured but
    // nothing in this crate can ever act on it — WSS is selected.
    assert_eq!(select_transport(&config), SelectedTransport::Wss);
}

// Companion to the test above: with the `grpc` feature actually compiled
// in, the same configuration must flip the other way — a configured gRPC
// endpoint now outranks WSS. Without this test, `cargo test -p ingest
// --features grpc` silently never exercised the `#[cfg(feature = "grpc")]`
// branch of `select_transport` at all; the old unconditional version of
// the test above just failed instead.
#[test]
#[cfg(feature = "grpc")]
fn a_configured_grpc_endpoint_is_preferred_when_the_grpc_feature_is_on() {
    let config = IngestConfig::new(subscription())
        .with_grpc_endpoint("https://paid-geyser.example.invalid:443")
        .with_ws_url("wss://free.example.invalid/ws");

    assert_eq!(select_transport(&config), SelectedTransport::Grpc);
}

#[test]
fn with_no_transport_at_all_poll_is_the_last_resort() {
    let config = IngestConfig::new(subscription());
    assert_eq!(select_transport(&config), SelectedTransport::Poll);
}

#[test]
fn a_ws_url_alone_selects_wss() {
    let config = IngestConfig::new(subscription()).with_ws_url("wss://free.example.invalid/ws");
    assert_eq!(select_transport(&config), SelectedTransport::Wss);
}
