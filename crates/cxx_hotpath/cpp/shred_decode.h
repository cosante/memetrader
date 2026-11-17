// Header for shred/geyser frame decode.
//
// **Documented scope note**: Solana's real turbine shred wire format
// (erasure-coded, merkle-proofed, variable-length) and the real geyser
// plugin protobuf frame format are both externally specified elsewhere
// (`protos/` in `proto`, FP-09) and are out of this crate's listed
// dependencies (`cxx_hotpath` depends only on `types`/`logredact`, not
// `proto`). Rather than silently reimplement a partial, likely-wrong
// subset of either external format and call it "real", this crate
// defines its own small, explicit frame format below — a format this
// crate itself owns end to end, so "faster than the safe Rust path
// when measured" has an honest, fully-specified thing to be fast at.
// Mapping this onto the real turbine/geyser wire bytes 1:1 is a named,
// unbuilt follow-up for whichever crate first needs it (`ingest`,
// FP-10, already has its own real Yellowstone gRPC path and does not
// need this).
//
// `ShredFrame` wire format (little-endian, no padding):
//   bytes [0..8)   u64  slot
//   bytes [8..12)  u32  index
//   byte  [12]     u8   kind   (0 = data, 1 = code; anything else is
//                               rejected)
//   bytes [13..)        payload (the rest of the buffer, copied as-is)
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace memetrader::hotpath {

struct FrameParseOutcome {
  bool ok = false;
  uint64_t slot = 0;
  uint32_t index = 0;
  uint8_t kind = 0;
  std::vector<uint8_t> payload;
  std::string error;
};

// Parses one frame per the wire format documented above. Never throws;
// a too-short buffer or an unknown `kind` byte is reported in
// `FrameParseOutcome::error` with `ok = false`.
FrameParseOutcome parse_frame_bytes(const uint8_t *data, size_t len);

} // namespace memetrader::hotpath
