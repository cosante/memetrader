#include "util.h"

namespace memetrader::hotpath::util {

bool read_u8_le(const uint8_t *data, size_t len, size_t offset,
                 uint8_t &out) {
  if (data == nullptr || offset >= len) {
    return false;
  }
  out = data[offset];
  return true;
}

bool read_u32_le(const uint8_t *data, size_t len, size_t offset,
                  uint32_t &out) {
  if (data == nullptr || offset + sizeof(uint32_t) > len) {
    return false;
  }
  uint32_t value = 0;
  for (size_t i = 0; i < sizeof(uint32_t); ++i) {
    value |= static_cast<uint32_t>(data[offset + i]) << (8 * i);
  }
  out = value;
  return true;
}

bool read_u64_le(const uint8_t *data, size_t len, size_t offset,
                  uint64_t &out) {
  if (data == nullptr || offset + sizeof(uint64_t) > len) {
    return false;
  }
  uint64_t value = 0;
  for (size_t i = 0; i < sizeof(uint64_t); ++i) {
    value |= static_cast<uint64_t>(data[offset + i]) << (8 * i);
  }
  out = value;
  return true;
}

} // namespace memetrader::hotpath::util
