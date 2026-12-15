//! Parabolic for Claude Code: the verified launch pool (`programs/dev-pool`)
//! as MCP tools. A builder checks their score, links their wallet, locks a
//! Meteora DBC launch and manages it; a holder claims after a forfeit.
//! Signs with the local Solana wallet; every write simulates first and is
//! sent only with `send=true`.

pub mod builder;
pub mod chatgpt;
pub mod community;
pub mod ctx;
pub mod guards;
pub mod holder;
pub mod launch;
pub mod market_data;
pub mod protocol;
pub mod rescue;
pub mod tools;
pub mod transport_http;
pub mod venues;
