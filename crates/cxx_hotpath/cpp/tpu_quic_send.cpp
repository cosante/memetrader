#include "tpu_quic_send.h"
#include "hotpath.h"

#include <cerrno>
#include <cstring>
#include <netdb.h>
#include <sys/socket.h>
#include <unistd.h>

namespace memetrader::hotpath {

RawSendOutcome send_signed_bytes_udp(const std::string &host, uint16_t port,
                                      const uint8_t *data, size_t len) {
  RawSendOutcome outcome;

  if (data == nullptr || len == 0) {
    outcome.error = "empty signed-bytes buffer";
    return outcome;
  }

  struct addrinfo hints{};
  hints.ai_family = AF_UNSPEC;
  hints.ai_socktype = SOCK_DGRAM;
  hints.ai_protocol = IPPROTO_UDP;

  struct addrinfo *resolved = nullptr;
  const std::string port_str = std::to_string(port);
  int gai_rc = getaddrinfo(host.c_str(), port_str.c_str(), &hints, &resolved);
  if (gai_rc != 0 || resolved == nullptr) {
    outcome.error = std::string("getaddrinfo failed: ") + gai_strerror(gai_rc);
    return outcome;
  }

  int sock = socket(resolved->ai_family, resolved->ai_socktype,
                     resolved->ai_protocol);
  if (sock < 0) {
    outcome.error = std::string("socket() failed: ") + std::strerror(errno);
    freeaddrinfo(resolved);
    return outcome;
  }

  ssize_t sent = sendto(sock, data, len, 0, resolved->ai_addr,
                         resolved->ai_addrlen);
  if (sent < 0) {
    outcome.error = std::string("sendto() failed: ") + std::strerror(errno);
    close(sock);
    freeaddrinfo(resolved);
    return outcome;
  }

  close(sock);
  freeaddrinfo(resolved);

  outcome.ok = true;
  outcome.bytes_sent = static_cast<size_t>(sent);
  return outcome;
}

FfiSendResult hotpath_send_raw(rust::Str host, uint16_t port,
                                rust::Slice<const uint8_t> bytes) {
  const RawSendOutcome outcome = send_signed_bytes_udp(
      std::string(host), port, bytes.data(), bytes.size());
  FfiSendResult result;
  result.ok = outcome.ok;
  result.bytes_sent = outcome.bytes_sent;
  result.error = outcome.error;
  return result;
}

} // namespace memetrader::hotpath
