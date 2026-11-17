#include "tick_batch_simd.h"
#include "hotpath.h"

#include <limits>

namespace memetrader::hotpath {

TickBatchOutcome batch_prices(const double *data, size_t len) {
  TickBatchOutcome outcome;
  if (data == nullptr || len == 0) {
    return outcome;
  }

  double sum = 0.0;
  double min_v = std::numeric_limits<double>::infinity();
  double max_v = -std::numeric_limits<double>::infinity();

  // No cross-iteration data dependency beyond the three accumulators,
  // no branching on `data[i]`, no early exit — the shape a compiler
  // needs to auto-vectorize a reduction at `-O3`.
  for (size_t i = 0; i < len; ++i) {
    const double v = data[i];
    sum += v;
    min_v = v < min_v ? v : min_v;
    max_v = v > max_v ? v : max_v;
  }

  outcome.count = static_cast<uint64_t>(len);
  outcome.sum = sum;
  outcome.mean = sum / static_cast<double>(len);
  outcome.min = min_v;
  outcome.max = max_v;
  return outcome;
}

FfiTickRow hotpath_batch_ticks(rust::Slice<const double> prices) {
  const TickBatchOutcome outcome = batch_prices(prices.data(), prices.size());
  FfiTickRow row;
  row.count = outcome.count;
  row.sum = outcome.sum;
  row.mean = outcome.mean;
  row.min = outcome.min;
  row.max = outcome.max;
  return row;
}

} // namespace memetrader::hotpath
