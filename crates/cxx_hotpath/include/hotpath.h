// C++ header for cxx_hotpath's three real entry points (send, frame
// parse, tick batch) plus the leader-cache helpers layered on top of
// send. These are the exact function signatures `src/bridge.rs`'s
// `#[cxx::bridge]` module declares in its `unsafe extern "C++"` block;
// cxx generates the matching `FfiSendResult`/`FfiFrameResult`/
// `FfiTickRow` C++ struct definitions this header pulls in via the
// bridge-generated header below.
//
// Hard rule, enforced by this header's own shape, not just stated in
// prose: every function here takes only `rust::Str`/`rust::Slice<const
// std::uint8_t>`/`rust::Slice<const double>`/plain integers — never a
// key, a seed, or anything `keystore`/`signer` would recognize. See
// this crate's top-level `README.md`.
#pragma once

#include "cxx_hotpath/src/bridge.rs.h"

namespace memetrader::hotpath {

// Sends `bytes` as one raw UDP datagram to `host:port`. Never throws;
// failures are reported in the returned `FfiSendResult::error`.
FfiSendResult hotpath_send_raw(rust::Str host, uint16_t port,
                                rust::Slice<const uint8_t> bytes);

// Records (or replaces) the cached endpoint for `leader_id`.
void hotpath_cache_set_leader(rust::Str leader_id, rust::Str host,
                               uint16_t port);

// Returns whether an endpoint is currently cached for `leader_id`.
bool hotpath_cache_has_leader(rust::Str leader_id);

// Looks up the cached endpoint for `leader_id` and sends `bytes` to it.
FfiSendResult hotpath_cache_send(rust::Str leader_id,
                                  rust::Slice<const uint8_t> bytes);

// Parses one raw shred/geyser frame (this crate's own wire format).
FfiFrameResult hotpath_parse_frame(rust::Slice<const uint8_t> raw);

// Batches `prices` into one feature row.
FfiTickRow hotpath_batch_ticks(rust::Slice<const double> prices);

} // namespace memetrader::hotpath
