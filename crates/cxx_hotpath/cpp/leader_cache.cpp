#include "leader_cache.h"
#include "hotpath.h"
#include "tpu_quic_send.h"

namespace memetrader::hotpath {

void LeaderCache::set_endpoint(const std::string &leader_id,
                                const std::string &host, uint16_t port) {
  std::lock_guard<std::mutex> lock(mutex_);
  endpoints_[leader_id] = LeaderEndpoint{host, port};
}

bool LeaderCache::get_endpoint(const std::string &leader_id,
                                LeaderEndpoint &out) const {
  std::lock_guard<std::mutex> lock(mutex_);
  auto it = endpoints_.find(leader_id);
  if (it == endpoints_.end()) {
    return false;
  }
  out = it->second;
  return true;
}

size_t LeaderCache::size() const {
  std::lock_guard<std::mutex> lock(mutex_);
  return endpoints_.size();
}

namespace {
// Process-wide cache instance backing the three bridge-facing
// `hotpath_cache_*` functions below. Static-local init is thread-safe
// since C++11; `LeaderCache` itself serializes all access with its own
// mutex, so this singleton needs no further synchronization here.
LeaderCache &global_cache() {
  static LeaderCache cache;
  return cache;
}
} // namespace

void hotpath_cache_set_leader(rust::Str leader_id, rust::Str host,
                               uint16_t port) {
  global_cache().set_endpoint(std::string(leader_id), std::string(host),
                               port);
}

bool hotpath_cache_has_leader(rust::Str leader_id) {
  LeaderEndpoint unused;
  return global_cache().get_endpoint(std::string(leader_id), unused);
}

FfiSendResult hotpath_cache_send(rust::Str leader_id,
                                  rust::Slice<const uint8_t> bytes) {
  FfiSendResult result;
  LeaderEndpoint endpoint;
  const std::string leader_id_str(leader_id);
  if (!global_cache().get_endpoint(leader_id_str, endpoint)) {
    result.ok = false;
    result.bytes_sent = 0;
    result.error = "no cached leader endpoint for " + leader_id_str;
    return result;
  }
  const RawSendOutcome outcome = send_signed_bytes_udp(
      endpoint.host, endpoint.port, bytes.data(), bytes.size());
  result.ok = outcome.ok;
  result.bytes_sent = outcome.bytes_sent;
  result.error = outcome.error;
  return result;
}

} // namespace memetrader::hotpath
