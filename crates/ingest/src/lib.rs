//! `ingest`: market data ingest. Yellowstone gRPC when the owner has paid
//! for it (`--features grpc`), otherwise standard WSS subscriptions, with
//! a plain-HTTP RPC poller as the last resort. Filters to pump/Raydium/
//! Meteora/Jupiter plus allowlisted accounts (`filter.rs`), normalizes
//! vendor frames into [`PoolUpdate`]/[`TradeUpdate`] (`normalize.rs`), and
//! fans them out (`fanout.rs`) to every registered [`EventSink`] — the
//! future `decode`/`alpha`/`copy_trade` crates, and, when configured, a
//! raw-tick write into `storage::Store`.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-10-ingest.md` and
//! `plans/ss-2026-11-15/file-tree/10-ingest.md` for the full spec this
//! crate implements.
//!
//! **No real network beyond what the owner explicitly configures.** This
//! crate never reads or logs a key, never clears the kill switch, and
//! never exposes an MCP tool that raises a cap — it only watches public
//! market data and hands normalized events to whatever the caller wired
//! up downstream (`alpha`/`strategy`/`signer` decide what, if anything,
//! to *do* about a trade signal; `ingest` never calls any of them
//! itself).

#![forbid(unsafe_code)]

mod backoff;
mod config;
mod error;
mod fanout;
mod filter;
#[cfg(feature = "grpc")]
mod geyser;
mod metrics;
mod normalize;
mod poll;
mod slot;
mod wss;

use std::sync::Arc;

use async_trait::async_trait;

pub use backoff::{BackoffConfig, ReconnectBackoff};
pub use config::{
    config_from_env, config_from_pairs, AccountWatch, IngestConfig, ProgramWatch, Subscription,
};
pub use error::{IngestError, IngestResult};
pub use fanout::{EventSink, Fanout, StorageRawTickSink};
pub use filter::{is_spot_dex_venue, FilterContext};
#[cfg(feature = "grpc")]
pub use geyser::GeyserIngestor;
pub use metrics::{IngestMetrics, IngestMetricsSnapshot};
pub use normalize::{
    invoked_program_id_from_logs, normalize_account, normalize_log, AccountFrame, LogFrame,
    PoolUpdate, TradeUpdate,
};
pub use poll::PollIngestor;
pub use slot::SlotClock;
pub use wss::WssIngestor;

/// Runs one transport (gRPC, WSS, or poll) until a non-recoverable error,
/// internally handling reconnects/backoff — the caller awaits this once,
/// typically near the top of `main()`, and never has to retry it itself.
#[async_trait]
pub trait Ingestor: Send + Sync {
    async fn run(&self, fanout: Arc<Fanout>) -> IngestResult<()>;
}

/// Which transport [`select_transport`] would pick for a given
/// [`IngestConfig`], without actually connecting to anything — the pure
/// decision `tests/wss_fallback.rs` exercises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedTransport {
    Grpc,
    Wss,
    Poll,
}

/// Picks gRPC only when the `grpc` feature is compiled in *and* a gRPC
/// endpoint is configured; otherwise WSS when a `ws_url` is configured;
/// otherwise poll. Free WSS is deliberately preferred over a configured-
/// but-unreachable gRPC endpoint never happens here — if `grpc_endpoint`
/// is set and the feature is on, this always picks gRPC, exactly as
/// documented in `README.md` ("paid gRPC is an owner cost decision").
pub fn select_transport(config: &IngestConfig) -> SelectedTransport {
    #[cfg(feature = "grpc")]
    if config.grpc_endpoint.is_some() {
        return SelectedTransport::Grpc;
    }
    if config.ws_url.is_some() {
        return SelectedTransport::Wss;
    }
    SelectedTransport::Poll
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_transport_configured_at_all_poll_is_the_last_resort() {
        let config = IngestConfig::new(Subscription::new(
            [ProgramWatch {
                program_id: "P1".to_string(),
                venue: types::Venue::Pump,
            }],
            [],
            [],
        ));
        assert_eq!(select_transport(&config), SelectedTransport::Poll);
    }

    #[test]
    fn a_configured_ws_url_selects_wss() {
        let config = IngestConfig::new(Subscription::new(
            [ProgramWatch {
                program_id: "P1".to_string(),
                venue: types::Venue::Pump,
            }],
            [],
            [],
        ))
        .with_ws_url("wss://example.invalid/ws");
        assert_eq!(select_transport(&config), SelectedTransport::Wss);
    }
}
