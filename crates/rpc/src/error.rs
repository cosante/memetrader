//! `RpcError`: every failure mode this crate can surface. Every variant
//! carries the owner-given endpoint *name* (e.g. `"primary"`), never the
//! endpoint URL — a devnet/mainnet RPC URL is often keyed
//! (`?api-key=...`) and must never end up in an error message that gets
//! logged or shown to an agent.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RpcError {
    #[error("http error talking to endpoint {endpoint}: {detail}")]
    Http { endpoint: String, detail: String },
    #[error("endpoint {endpoint} returned invalid JSON: {detail}")]
    InvalidJson { endpoint: String, detail: String },
    #[error("endpoint {endpoint} returned an RPC error (code {code}): {message}")]
    RpcReturnedError {
        endpoint: String,
        code: i64,
        message: String,
    },
    #[error("endpoint {endpoint} returned a response this crate could not parse: {detail}")]
    InvalidResponse { endpoint: String, detail: String },
    #[error("request to endpoint {endpoint} timed out")]
    Timeout { endpoint: String },
    #[error("every configured endpoint failed: {attempts:?}")]
    AllEndpointsFailed { attempts: Vec<String> },
    #[error("no endpoints are configured")]
    NoEndpoints,
    #[error("websocket error talking to endpoint {endpoint}: {detail}")]
    WebSocket { endpoint: String, detail: String },
}

pub type RpcResult<T> = Result<T, RpcError>;
