//! Errors raised by every ingest transport (geyser/wss/poll) and the
//! normalize/filter/fanout stages between them.

use thiserror::Error;

/// Everything that can go wrong inside `ingest`. Carries enough detail to
/// log and decide whether to reconnect, but never a key, a token, or a raw
/// URL (callers format those through `std::fmt::Debug` impls elsewhere
/// that already redact, same convention `rpc::EndpointConfig` uses).
#[derive(Debug, Error)]
pub enum IngestError {
    #[error("ingest config invalid: {reason}")]
    Config { reason: String },

    #[error("ingest transport connect failed ({transport}): {detail}")]
    Connect {
        transport: &'static str,
        detail: String,
    },

    /// The underlying stream ended or the server reset it — the caller's
    /// reconnect loop should back off and retry with the same filter/
    /// subscription, not give up.
    #[error("ingest stream reset ({transport}): {detail}")]
    StreamReset {
        transport: &'static str,
        detail: String,
    },

    #[error("ingest could not decode a vendor frame: {reason}")]
    Decode { reason: String },

    #[error("ingest fanout channel closed")]
    ChannelClosed,
}

impl IngestError {
    pub fn config(reason: impl Into<String>) -> Self {
        Self::Config {
            reason: reason.into(),
        }
    }

    pub fn connect(transport: &'static str, detail: impl Into<String>) -> Self {
        Self::Connect {
            transport,
            detail: detail.into(),
        }
    }

    pub fn stream_reset(transport: &'static str, detail: impl Into<String>) -> Self {
        Self::StreamReset {
            transport,
            detail: detail.into(),
        }
    }

    pub fn decode(reason: impl Into<String>) -> Self {
        Self::Decode {
            reason: reason.into(),
        }
    }
}

pub type IngestResult<T> = Result<T, IngestError>;
