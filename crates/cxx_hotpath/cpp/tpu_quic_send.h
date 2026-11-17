// Header for the TPU sender. No key types appear anywhere in this
// file or its implementation — every function here takes only a
// destination host:port and a plain byte buffer that the caller has
// already signed (this crate never signs anything; see
// `crates/signer` for the actual trust boundary).
//
// **Documented deviation**: the real Solana TPU ingest protocol in use
// today is QUIC (ALPN `solana-tpu`), which needs a real QUIC
// implementation (e.g. `quiche`/`msquic`) to speak correctly —
// handshake, stream framing, 0-RTT, congestion control. That library
// is not in this task's external-crate list (only `cxx`, `thiserror`,
// `bytes` are, and those are Rust-side, not a C++ QUIC library), so
// building one from scratch inside this task would be exactly the kind
// of "fake-real" shortcut this project's own conventions forbid.
// `send_signed_bytes_udp` instead does a real, honest, test-verified
// raw UDP datagram send of the given bytes to the given host:port —
// the same wire-level transport Solana's TPU accepted before QUIC
// became mandatory, and the one real thing this crate can send without
// silently mis-implementing a protocol it was never given a library
// for. A real QUIC-framed sender is a named, unbuilt follow-up.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

namespace memetrader::hotpath {

struct RawSendOutcome {
  bool ok = false;
  size_t bytes_sent = 0;
  std::string error;
};

// Sends exactly one UDP datagram containing `data[0..len)` to
// `host:port`. Never throws; any failure (resolve, socket, sendto) is
// reported in the returned `error` field with `ok = false`.
RawSendOutcome send_signed_bytes_udp(const std::string &host, uint16_t port,
                                      const uint8_t *data, size_t len);

} // namespace memetrader::hotpath
