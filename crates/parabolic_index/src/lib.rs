//! Parabolic indexer. Rebuilds every public fact about verified launches
//! from chain history into Postgres:
//! - `events`: every dev-pool event (verifications, locks, fee deposits,
//!   harvests, claims, unlocks, forfeits, holder roots, sweeps);
//! - `trades`: every Meteora DBC bonding-curve trade on Parabolic configs;
//! - `pump_trades`: pump.fun curve trades of launches made with `pad=pump_fun`
//!   (`launch_trades` is the view over both pads);
//! - `dbc_pools`, `launches`, `devs`, `holders`: current account state;
//! - `reconciliations`: event totals checked against on-chain totals.
//!
//! Followed addresses: the dev-pool program, each Parabolic partner config
//! (every pool creation and swap names it), every attached DBC pool and
//! every launch mint (which is how pump.fun-pad trades are found).

#![forbid(unsafe_code)]

pub mod chapters;
pub mod events;
pub mod ingest;
pub mod reconcile;
pub mod records;
pub mod schedule;
pub mod snapshot;
pub mod store;
pub mod tx;

pub use ingest::{Indexer, TickReport};

/// Local default; production points this at a managed Postgres.
pub const DEFAULT_DATABASE_URL: &str = "postgres://localhost/parabolic";
pub const DEFAULT_RPC_URL: &str = "https://api.devnet.solana.com";
