//! An empty input buffer is refused before this crate ever touches a
//! bridge function — true on every build, `native` feature on or off,
//! since the check happens in plain Rust in `src/send.rs`/`src/shred.rs`/
//! `src/batch.rs` before any `#[cfg(feature = "native")]` dispatch arm
//! runs.

use cxx_hotpath::{
    Batch, CxxHotSend, CxxShredParser, CxxTickBatcher, HotSend, HotpathError, ShredParser,
    SignedBytes, TickBatcher,
};

#[test]
fn empty_signed_bytes_buffer_is_refused() {
    let sender = CxxHotSend;
    let empty = SignedBytes(bytes::Bytes::new());
    let err = sender.send_signed("127.0.0.1", 9, &empty).unwrap_err();
    assert!(matches!(err, HotpathError::EmptyInput));
}

#[test]
fn empty_signed_bytes_buffer_is_refused_for_cache_send_too() {
    let sender = CxxHotSend;
    let empty = SignedBytes(bytes::Bytes::new());
    let err = sender.cache_send("some-leader", &empty).unwrap_err();
    assert!(matches!(err, HotpathError::EmptyInput));
}

#[test]
fn empty_frame_buffer_is_refused() {
    let parser = CxxShredParser;
    let err = parser.parse(&[]).unwrap_err();
    assert!(matches!(err, HotpathError::EmptyInput));
}

#[test]
fn empty_price_slice_is_refused() {
    let batcher = CxxTickBatcher;
    let err = batcher.batch(&[]).unwrap_err();
    assert!(matches!(err, HotpathError::EmptyInput));
}

#[test]
fn an_empty_price_slice_through_the_scalar_fallback_directly_is_a_zeroed_batch_not_an_error() {
    // `scalar_batch` itself (used as the `native`-off fallback body,
    // and as every build's ground truth in `batch_matches_scalar.rs`)
    // is infallible — the `EmptyInput` refusal lives one layer up in
    // `CxxTickBatcher::batch`, not in `scalar_batch` itself. Documented
    // in `cpp/tick_batch_simd.h`'s own doc comment for the C++ side.
    let batch = cxx_hotpath::scalar_batch(&[]);
    assert_eq!(
        batch,
        Batch {
            count: 0,
            sum: 0.0,
            mean: 0.0,
            min: 0.0,
            max: 0.0
        }
    );
}
