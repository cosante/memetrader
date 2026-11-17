//! The real tick batcher's output matches a plain scalar Rust
//! reduction over the same fixture, on every build. With the `native`
//! feature off, `CxxTickBatcher` *is* the scalar path (see
//! `src/batch.rs`), so this is definitionally true; with `native` on,
//! this is a genuine cross-check between the real C++ SIMD-shaped
//! reduction (`cpp/tick_batch_simd.cpp`) and the Rust one.

use cxx_hotpath::{scalar_batch, CxxTickBatcher, TickBatcher};

fn assert_batches_close(lhs: cxx_hotpath::Batch, rhs: cxx_hotpath::Batch) {
    assert_eq!(lhs.count, rhs.count);
    assert!((lhs.sum - rhs.sum).abs() < 1e-9, "{lhs:?} vs {rhs:?}");
    assert!((lhs.mean - rhs.mean).abs() < 1e-9, "{lhs:?} vs {rhs:?}");
    assert!((lhs.min - rhs.min).abs() < 1e-9, "{lhs:?} vs {rhs:?}");
    assert!((lhs.max - rhs.max).abs() < 1e-9, "{lhs:?} vs {rhs:?}");
}

#[test]
fn a_small_fixture_matches() {
    let prices = [100.5, 101.25, 99.75, 103.0, 98.0, 100.0];
    let via_native = CxxTickBatcher.batch(&prices).unwrap();
    let via_scalar = scalar_batch(&prices);
    assert_batches_close(via_native, via_scalar);
}

#[test]
fn a_single_price_matches() {
    let prices = [42.0];
    let via_native = CxxTickBatcher.batch(&prices).unwrap();
    let via_scalar = scalar_batch(&prices);
    assert_batches_close(via_native, via_scalar);
    assert_eq!(via_native.count, 1);
    assert_eq!(via_native.min, 42.0);
    assert_eq!(via_native.max, 42.0);
}

#[test]
fn negative_and_fractional_prices_match() {
    let prices = [-5.5, 0.0, -0.001, 7.125, -7.125];
    let via_native = CxxTickBatcher.batch(&prices).unwrap();
    let via_scalar = scalar_batch(&prices);
    assert_batches_close(via_native, via_scalar);
}

#[test]
fn a_larger_fixture_matches() {
    let prices: Vec<f64> = (0..1000).map(|i| (i as f64) * 0.37 - 50.0).collect();
    let via_native = CxxTickBatcher.batch(&prices).unwrap();
    let via_scalar = scalar_batch(&prices);
    assert_batches_close(via_native, via_scalar);
}
