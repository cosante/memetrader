// A thread-safe cache of current TPU leader endpoints. Public data
// only: a validator identity pubkey (as a plain base58 string, the
// same string anyone can read from `getSlotLeaders`) mapped to the
// host:port this crate should send already-signed bytes to. This file
// never fetches anything itself — whatever process calls `set_endpoint`
// is responsible for sourcing that mapping (the `rpc` crate, in a
// future `apex`/`lander` wiring; `cxx_hotpath` itself does not depend
// on `rpc`, by design, per this crate's own workspace-dependency list).
#pragma once

#include <cstdint>
#include <mutex>
#include <string>
#include <unordered_map>

namespace memetrader::hotpath {

struct LeaderEndpoint {
  std::string host;
  uint16_t port = 0;
};

class LeaderCache {
public:
  // Records (or replaces) the endpoint for `leader_id`.
  void set_endpoint(const std::string &leader_id, const std::string &host,
                     uint16_t port);

  // Looks up the endpoint for `leader_id`. Returns false (leaving `out`
  // unchanged) if nothing has been cached for it yet.
  bool get_endpoint(const std::string &leader_id, LeaderEndpoint &out) const;

  // Number of endpoints currently cached. Test-only convenience.
  size_t size() const;

private:
  mutable std::mutex mutex_;
  std::unordered_map<std::string, LeaderEndpoint> endpoints_;
};

} // namespace memetrader::hotpath
