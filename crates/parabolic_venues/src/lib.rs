//! Parabolic on the meme-coin venues people already trade on.
//!
//! - [`links`]: token and wallet pages on pump.fun, Axiom, GMGN, BullX,
//!   Terminal, Photon, DexScreener, Jupiter, Solscan (pure, no network).
//! - [`jupiter`], [`dexscreener`]: read-only public data (no keys).
//! - [`rugcheck`]: RugCheck's public risk report (no key).
//! - [`crosscheck`]: what those venues say about a Parabolic launch next
//!   to Parabolic's chain state, with every disagreement.
//! - [`serial_dev`]: the `recent-dbc` watcher — Jupiter's newest Meteora
//!   DBC mints, each flagged for a serial-launching dev wallet.
//! - [`trackers`]: verified devs as wallet-tracker imports (GMGN JSON, CSV).
//!
//! The launchpad's own on-chain identity (Meteora DBC `PartnerMetadata`)
//! is built in `devpool_client::dbc_metadata`.

pub mod crosscheck;
pub mod dexscreener;
pub mod jupiter;
pub mod links;
pub mod rugcheck;
pub mod serial_dev;
pub mod trackers;

pub use links::{token_links, trade_links, wallet_links, Cluster, Kind, VenueLink};

/// One HTTP client for the public APIs: short timeout, plain user agent.
pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("parabolic-venues/1")
        .build()
        .expect("static reqwest config")
}
