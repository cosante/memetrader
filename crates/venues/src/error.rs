//! `VenueError`: every failure mode this crate can surface. Every HTTP
//! and websocket variant carries the owner-given venue *name*, never a
//! raw URL — like `rpc::RpcError`, this is so a keyed query string on a
//! venue config never ends up rendered into an error message that gets
//! logged or shown to an agent.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum VenueError {
    #[error("http error talking to venue {venue}: {detail}")]
    Http { venue: String, detail: String },
    #[error("venue {venue} returned invalid JSON: {detail}")]
    InvalidJson { venue: String, detail: String },
    #[error("venue {venue} returned a non-success response (status {status}): {detail}")]
    VenueReturnedError {
        venue: String,
        status: u16,
        detail: String,
    },
    #[error("request to venue {venue} timed out")]
    Timeout { venue: String },
    #[error("websocket error talking to venue {venue}: {detail}")]
    WebSocket { venue: String, detail: String },
    #[error("host {host} is not on the default allowlist for venue {venue}")]
    HostNotAllowed { venue: String, host: String },
    #[error(transparent)]
    Rpc(#[from] rpc::RpcError),
}

pub type VenueResult<T> = Result<T, VenueError>;
