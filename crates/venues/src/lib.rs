//! `venues`: common venue client traits and official HTTP/WS helpers.
//! **No private terminal APIs.** [`links`] builds plain deep-link URLs
//! for a human to open in a browser; nothing in this crate wraps
//! Axiom's, Padre's, Photon's, BullX's, or Fomo's private API, or holds
//! a session for one.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-23-venues.md` and
//! `plans/ss-2026-11-15/file-tree/23-venues.md` for the full spec this
//! crate implements.
//!
//! This crate never signs anything and never reads a key: a private
//! venue client (`apex`, FP-24) builds its own signed headers via
//! `signer` and hands them into [`http::RequestSpec::header`]; this
//! crate only ever sees bytes that are already signed.

#![forbid(unsafe_code)]

pub mod error;
pub mod http;
pub mod links;
pub mod rates;
pub mod ws;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use error::{VenueError, VenueResult};
pub use http::{HttpClient, RequestSpec, VenueConfig};
pub use links::{all_deep_links, Terminal};
pub use rates::{RateLimit, RateLimiters};
pub use ws::VenueWsSubscription;

/// One venue's current top-of-book/last-trade snapshot, as returned by
/// that venue's own public API — never a derived/aggregated price
/// across venues (a future `strategy`/`risk` concern, not this crate's).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ticker {
    pub venue: types::Venue,
    /// The venue's own symbol/identifier (not every venue addresses a
    /// market by the raw base58 mint pubkey).
    pub symbol: String,
    pub last_price_usd: f64,
    pub bid_price_usd: Option<f64>,
    pub ask_price_usd: Option<f64>,
    pub volume_24h_usd: Option<f64>,
    /// Always UTC, same convention as `types::ExchangeTimestamp` (whose
    /// own `.0` this is built from) — stored as a plain
    /// `DateTime<Utc>` here, not the wrapper itself, since
    /// `ExchangeTimestamp` does not derive `Serialize`/`Deserialize`
    /// (same reason `kill::KillState::tripped_at` stores `.0` rather
    /// than the wrapper).
    pub observed_at: DateTime<Utc>,
    /// Stamped by [`stamp_current_slot`] when a caller chose to fetch
    /// one; `None` for a ticker built from a fixture, or without an RPC
    /// confirmer on hand.
    pub observed_slot: Option<u64>,
}

impl Ticker {
    pub fn new(venue: types::Venue, symbol: impl Into<String>, last_price_usd: f64) -> Self {
        Self {
            venue,
            symbol: symbol.into(),
            last_price_usd,
            bid_price_usd: None,
            ask_price_usd: None,
            volume_24h_usd: None,
            observed_at: types::ExchangeTimestamp::now().0,
            observed_slot: None,
        }
    }

    pub fn with_slot(mut self, slot: u64) -> Self {
        self.observed_slot = Some(slot);
        self
    }
}

/// A perp venue's current funding snapshot for one instrument (e.g.
/// ApeX Omni's `BTC-USDC`). Hourly funding accounting into realized P&L
/// is `apex::funding`'s job (FP-24); this type only carries the venue's
/// own published numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FundingInfo {
    pub funding_rate: f64,
    pub next_funding_at: DateTime<Utc>,
    pub mark_price_usd: f64,
}

/// Every official venue client this workspace builds implements this —
/// a future `apex::ApexOmniClient` (FP-24) is the first, perps-only,
/// example. Object-safe (`dyn VenueClient`), same convention `rpc`'s
/// `Sender`/`Confirmer`/`Simulator` traits already use.
#[async_trait]
pub trait VenueClient: Send + Sync {
    fn venue(&self) -> types::Venue;
    async fn ticker(&self, symbol: &str) -> VenueResult<Ticker>;
}

/// A venue that also publishes funding (perps only, today: ApeX Omni).
/// Kept as its own trait rather than folded into [`VenueClient`] so a
/// future spot-only venue client is never forced to implement a funding
/// method it has no real answer for.
#[async_trait]
pub trait BookSource: Send + Sync {
    fn venue(&self) -> types::Venue;
    async fn funding(&self, symbol: &str) -> VenueResult<FundingInfo>;
}

/// Official API hosts this crate's [`http::HttpClient`] and [`ws`]
/// helpers are expected to talk to. A private-terminal host (Axiom,
/// Padre, Photon, BullX, Fomo — see [`links::Terminal::host`]) is
/// deliberately never in this list: those terminals' own APIs are never
/// wrapped by this crate, only linked to as a UI convenience for a
/// human. [`http::HttpClient::new`] logs (never errors on) a host
/// outside this list, since a future official venue not yet added here
/// must still be usable.
pub const DEFAULT_HOST_ALLOWLIST: &[&str] = &[
    "pump.fun",
    "frontend-api.pump.fun",
    "api.jup.ag",
    "api.raydium.io",
    "universal-search-api.raydium.io",
    "api.meteora.ag",
    "api.omni.apex.exchange",
    "quote.omni.apex.exchange",
    "testnet-api.omni.apex.exchange",
];

/// Whether `host` is one of this crate's known-official API hosts. See
/// [`DEFAULT_HOST_ALLOWLIST`].
pub fn is_default_allowed_host(host: &str) -> bool {
    DEFAULT_HOST_ALLOWLIST.contains(&host)
}

/// Fetches the current chain slot via `confirmer` and stamps it onto
/// `ticker` — the same `rpc::Confirmer`-stamping convention
/// `portfolio::snapshot::stamp_current_slot` (FP-22) already
/// established, so a `Ticker`'s on-chain recency is checkable the same
/// way a portfolio snapshot's is. The one place in this crate that
/// performs Solana RPC I/O; everything else here talks to a venue's own
/// HTTP/WS API.
pub async fn stamp_current_slot(
    confirmer: &dyn rpc::Confirmer,
    ticker: Ticker,
) -> VenueResult<Ticker> {
    let slot = confirmer.current_slot().await?;
    Ok(ticker.with_slot(slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_allowlist_never_contains_a_private_terminal_host() {
        for terminal in Terminal::ALL {
            assert!(
                !is_default_allowed_host(terminal.host()),
                "{terminal:?}'s host {} must never be a default-allowed API host",
                terminal.host()
            );
        }
    }

    #[test]
    fn default_allowlist_contains_the_known_official_hosts() {
        assert!(is_default_allowed_host("pump.fun"));
        assert!(is_default_allowed_host("api.jup.ag"));
        assert!(!is_default_allowed_host("not-a-real-host.example"));
    }

    struct FixedSlotConfirmer(u64);

    #[async_trait]
    impl rpc::Confirmer for FixedSlotConfirmer {
        async fn confirm_signature(
            &self,
            _signature: &str,
        ) -> rpc::RpcResult<rpc::ConfirmationStatus> {
            Ok(rpc::ConfirmationStatus::Unknown)
        }

        async fn current_slot(&self) -> rpc::RpcResult<u64> {
            Ok(self.0)
        }
    }

    #[tokio::test]
    async fn stamp_current_slot_fetches_a_real_slot_through_the_confirmer_trait() {
        let ticker = Ticker::new(types::Venue::Jupiter, "SOL-USD", 142.5);
        assert_eq!(ticker.observed_slot, None);

        let stamped = stamp_current_slot(&FixedSlotConfirmer(99), ticker)
            .await
            .unwrap();
        assert_eq!(stamped.observed_slot, Some(99));
    }
}
