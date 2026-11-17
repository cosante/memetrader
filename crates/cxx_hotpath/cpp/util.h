// Shared C++ helpers for cxx_hotpath: endian-safe little-endian reads
// with explicit bounds checks, and nothing else. No networking, no
// state, no key-shaped data ever passes through here.
#pragma once

#include <cstddef>
#include <cstdint>

namespace memetrader::hotpath::util {

// Reads a little-endian uint8_t at `offset`. Returns false (leaving
// `out` unchanged) if `offset >= len`, instead of reading out of
// bounds.
bool read_u8_le(const uint8_t *data, size_t len, size_t offset,
                 uint8_t &out);

// Reads a little-endian uint32_t at `offset`. Returns false (leaving
// `out` unchanged) if the 4 bytes at `offset` would run past `len`.
bool read_u32_le(const uint8_t *data, size_t len, size_t offset,
                  uint32_t &out);

// Reads a little-endian uint64_t at `offset`. Returns false (leaving
// `out` unchanged) if the 8 bytes at `offset` would run past `len`.
bool read_u64_le(const uint8_t *data, size_t len, size_t offset,
                  uint64_t &out);

} // namespace memetrader::hotpath::util
