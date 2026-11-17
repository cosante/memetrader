# venues

Official APIs only; deep-links are not execution.

This crate is the shared transport layer every official venue client
(ApeX Omni's `apex`, FP-24, is the first) builds on: an owner-configured
[`http::VenueConfig`]/[`http::HttpClient`] for signed/unsigned REST
calls, a public [`ws::VenueWsSubscription`] helper, and a per-venue
[`rates::RateLimiters`] token bucket so no caller can ever overrun a
venue's documented rate limit. [`VenueClient`]/[`BookSource`] are the
two traits a concrete venue client implements so `apex` and any later
official venue (pump.fun, Jupiter, Raydium, Meteora) look the same to
their callers.

## Shape

- [`http::VenueConfig`]: base URL, optional WS URL, request timeout.
  Its [`std::fmt::Debug`] impl only ever prints the host, never the
  full URL — the same convention `rpc::EndpointConfig` uses, in case a
  future venue's URL ever carries a key as a query parameter.
- [`http::RequestSpec`] / [`http::HttpClient`]: a signed-or-unsigned
  request shape plus the one place in this crate that opens a real HTTP
  connection. **This crate never computes a signature** — a private
  venue client builds its own signed headers via `signer` and hands
  them into `RequestSpec::header`; `HttpClient` only ever sees bytes
  that are already signed, or a plain unsigned public request.
- [`ws::VenueWsSubscription`]: connects to a venue's public WS feed,
  sends a caller-built subscribe message, and yields parsed JSON
  frames. No key, no auth header, nothing private.
- [`rates::RateLimiters`] / [`rates::RateLimit`]: a token bucket per
  [`types::Venue`]. [`http::HttpClient::send_json`] calls
  [`rates::RateLimiters::acquire`] before every request — a caller
  that exceeds the configured budget is delayed, never let through and
  never erroring.
- [`links::Terminal`] / [`links::all_deep_links`]: plain `https://` URL
  builders for Axiom, Padre, Photon, BullX, and Fomo — a dashboard/report
  convenience for a human to click through to a familiar UI. **These
  hosts are never on [`DEFAULT_HOST_ALLOWLIST`]** and this crate never
  calls any of them over HTTP/WS; a deep link is not an execution path.
- [`VenueClient`] / [`BookSource`]: the two traits a concrete official
  venue client implements (`ticker`, and — perps only — `funding`).
  Object-safe (`dyn VenueClient`), same convention `rpc`'s own
  `Sender`/`Confirmer`/`Simulator` traits already use.
- [`stamp_current_slot`]: stamps a [`Ticker`] with the current Solana
  slot via `rpc::Confirmer` — the same stamping convention
  `portfolio::snapshot::stamp_current_slot` (FP-22) already established,
  so a ticker's on-chain recency is checkable the same way a portfolio
  snapshot's is. The one place in this crate that performs Solana RPC
  I/O; everything else talks to a venue's own HTTP/WS API.

## Scope boundary

No private terminal APIs are wrapped here, ever (see
`DECISIONS.md`/the owner's standing rule on this). Adding a new
[`links::Terminal`] only ever adds a plain URL builder, never a client
for that terminal's own API. No cap is raised, no kill switch is
cleared, and no keystore is touched or exported by anything in this
crate — it does not depend on `keystore` or `signer` at all.
