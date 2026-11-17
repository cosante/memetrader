//! [`HotpathError`]: the one error type every public function in this
//! crate returns.

/// Errors this crate can return. Never carries a key, a signature, or
/// anything [`logredact`] would need to redact — every variant here is
/// either a plain validation failure or a plain transport/parse failure
/// over data that was already public (an already-signed transaction's
/// wire bytes, a shred/geyser frame, a batch of trade prices).
#[derive(Debug, thiserror::Error)]
pub enum HotpathError {
    /// The caller offered an empty buffer (signed-bytes, a frame, or a
    /// price slice) before this crate ever touched a bridge or a
    /// socket.
    #[error("hotpath: refused an empty input")]
    EmptyInput,

    /// The `native` cargo feature is off, so no C++ is compiled in and
    /// this operation has no real implementation to run. Returned
    /// instead of a fabricated success — see this crate's `README.md`.
    #[error("hotpath: the `native` feature is not compiled in, this operation is unavailable")]
    NotCompiled,

    /// A raw shred/geyser frame failed to parse (too short, or an
    /// unknown `kind` byte).
    #[error("hotpath: could not parse frame: {0}")]
    InvalidFrame(String),

    /// The underlying transport (today: a raw UDP datagram send to a
    /// given host:port) failed. Never a reason to retry with a key —
    /// callers that want a retry/race policy already have one in
    /// `lander`.
    #[error("hotpath: send failed: {0}")]
    SendFailed(String),

    /// No leader endpoint has been cached for the given identifier
    /// (see [`crate::send::LeaderCache`]).
    #[error("hotpath: no cached leader endpoint for {0}")]
    NoCachedLeader(String),
}

/// Convenience alias used throughout this crate's public API.
pub type HotpathResult<T> = Result<T, HotpathError>;
