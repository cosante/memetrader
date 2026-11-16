//! `SimError`: this crate's own failure modes — a transport/parse problem
//! talking to an RPC endpoint, or a malformed [`crate::SimRequest`].
//!
//! **Not** the same thing as [`crate::report::SimFail`]: a `SimFail` is a
//! *successful* simulation result that happens to say "this trade would
//! not succeed" (bad slippage, a honeypot, insufficient compute budget).
//! `SimError` is this crate failing to produce a report at all.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SimError {
    #[error("rpc simulation failed: {0}")]
    Rpc(#[from] rpc::RpcError),

    #[error("invalid simulation request: {field}: {reason}")]
    InvalidRequest { field: &'static str, reason: String },

    #[error("could not decode a trade event out of the simulated transaction's logs: {0}")]
    Decode(#[from] decode::DecodeError),
}

pub type SimResult<T> = Result<T, SimError>;
