// Header for SIMD tick batching.
//
// **Documented scope note**: `batch_prices` is a plain, branch-free
// reduction loop over a contiguous `double` array, written so a
// `-O3`/`-march=native`-class compiler can auto-vectorize it (no data
// dependency between iterations, no early exit, no aliasing between
// the input and the accumulators). It is real, correct, and
// `tests/batch_matches_scalar.rs` checks its output against a plain
// scalar Rust reduction over the exact same input on every build
// (feature on or off). Hand-written AVX2/NEON intrinsics (to guarantee
// vectorization rather than hope for it from the compiler) are a
// named, unbuilt follow-up once a real workload shows the compiler is
// leaving performance on the table here.
#pragma once

#include <cstddef>
#include <cstdint>

namespace memetrader::hotpath {

struct TickBatchOutcome {
  uint64_t count = 0;
  double sum = 0.0;
  double mean = 0.0;
  double min = 0.0;
  double max = 0.0;
};

// Reduces `data[0..len)` into one feature row. `len == 0` returns a
// zeroed `TickBatchOutcome` (count 0, sum/mean/min/max all 0.0) rather
// than an error — an empty batch is a valid, if useless, batch; the
// cxx_hotpath-level "refuse empty input" rule (see
// `tests/bridge_refuses_empty.rs`) is enforced one layer up in Rust
// before this function is ever called with a real workload, not here.
TickBatchOutcome batch_prices(const double *data, size_t len);

} // namespace memetrader::hotpath
