#include "shred_decode.h"
#include "hotpath.h"
#include "util.h"

namespace memetrader::hotpath {

namespace {
constexpr size_t kHeaderLen = 8 + 4 + 1; // slot + index + kind

bool is_known_kind(uint8_t kind) { return kind == 0 || kind == 1; }
} // namespace

FrameParseOutcome parse_frame_bytes(const uint8_t *data, size_t len) {
  FrameParseOutcome outcome;

  if (data == nullptr || len == 0) {
    outcome.error = "empty frame buffer";
    return outcome;
  }
  if (len < kHeaderLen) {
    outcome.error = "frame buffer shorter than the fixed header (" +
                     std::to_string(kHeaderLen) + " bytes)";
    return outcome;
  }

  uint64_t slot = 0;
  uint32_t index = 0;
  uint8_t kind = 0;
  if (!util::read_u64_le(data, len, 0, slot) ||
      !util::read_u32_le(data, len, 8, index) ||
      !util::read_u8_le(data, len, 12, kind)) {
    outcome.error = "failed to read frame header";
    return outcome;
  }
  if (!is_known_kind(kind)) {
    outcome.error = "unknown frame kind byte: " + std::to_string(kind);
    return outcome;
  }

  outcome.ok = true;
  outcome.slot = slot;
  outcome.index = index;
  outcome.kind = kind;
  outcome.payload.assign(data + kHeaderLen, data + len);
  return outcome;
}

FfiFrameResult hotpath_parse_frame(rust::Slice<const uint8_t> raw) {
  const FrameParseOutcome outcome =
      parse_frame_bytes(raw.data(), raw.size());
  FfiFrameResult result;
  result.ok = outcome.ok;
  result.slot = outcome.slot;
  result.index = outcome.index;
  result.kind = outcome.kind;
  for (uint8_t byte : outcome.payload) {
    result.payload.push_back(byte);
  }
  result.error = outcome.error;
  return result;
}

} // namespace memetrader::hotpath
