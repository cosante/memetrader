//! The `#[cxx::bridge]` module: the one place in this crate that
//! declares the boundary between safe Rust and the C++ sources under
//! `cpp/`. Only compiled when the `native` cargo feature is on (see
//! `src/lib.rs`); `build.rs` only compiles/links `cpp/*.cpp` under the
//! same condition.
//!
//! Every function below takes only [`FfiSendResult`]/already-signed
//! byte slices, raw frame byte slices, or plain price slices — never
//! anything `keystore` or `signer` would recognize as key material.
//! `tests/no_secret_symbols.rs` checks this holds at both the C++
//! source-text level (always) and the compiled-object-symbol level
//! (under `native`).

#[cxx::bridge(namespace = "memetrader::hotpath")]
pub(crate) mod ffi {
    /// Outcome of one hot-path send attempt (direct or via the cached
    /// leader lookup).
    #[derive(Debug, Clone, PartialEq)]
    struct FfiSendResult {
        ok: bool,
        bytes_sent: usize,
        error: String,
    }

    /// Outcome of one shred/geyser frame parse.
    #[derive(Debug, Clone, PartialEq)]
    struct FfiFrameResult {
        ok: bool,
        slot: u64,
        index: u32,
        kind: u8,
        payload: Vec<u8>,
        error: String,
    }

    /// One SIMD-batched feature row over a slice of trade prices.
    #[derive(Debug, Clone, PartialEq)]
    struct FfiTickRow {
        count: u64,
        sum: f64,
        mean: f64,
        min: f64,
        max: f64,
    }

    unsafe extern "C++" {
        include!("cxx_hotpath/include/hotpath.h");

        /// Sends `bytes` (already-signed transaction wire bytes, never
        /// a key) as one raw UDP datagram to `host:port`. See
        /// `cpp/tpu_quic_send.h` for the documented QUIC-vs-UDP
        /// deviation.
        fn hotpath_send_raw(host: &str, port: u16, bytes: &[u8]) -> FfiSendResult;

        /// Records (or replaces) the cached endpoint for `leader_id`
        /// (a plain base58 validator identity string — public data).
        fn hotpath_cache_set_leader(leader_id: &str, host: &str, port: u16);

        /// Returns whether an endpoint is currently cached for
        /// `leader_id`.
        fn hotpath_cache_has_leader(leader_id: &str) -> bool;

        /// Looks up the cached endpoint for `leader_id` and sends
        /// `bytes` to it via [`hotpath_send_raw`]. `error` is set and
        /// `ok` is false if nothing is cached for `leader_id`.
        fn hotpath_cache_send(leader_id: &str, bytes: &[u8]) -> FfiSendResult;

        /// Parses one raw shred/geyser frame (this crate's own
        /// defined wire format — see `cpp/shred_decode.h`).
        fn hotpath_parse_frame(raw: &[u8]) -> FfiFrameResult;

        /// Batches `prices` into one feature row (count/sum/mean/
        /// min/max), written for auto-vectorization at `-O3`. See
        /// `cpp/tick_batch_simd.h` for the documented
        /// auto-vectorized-vs-hand-written-intrinsics deviation.
        fn hotpath_batch_ticks(prices: &[f64]) -> FfiTickRow;
    }
}
