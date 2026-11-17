# `apex`

Official ApeX Omni client for the owner's own perps: public data,
paper marks, live orders under policy. **ApeX Omni (apex.exchange) is
this workspace's first named perps venue** — see `types::Venue::ApexOmni`'s
own doc comment and `DECISIONS.md` item 3: "Apex" always means ApeX
Omni, never "Apex Terminal" or any other similarly named site.

Venue KYC is the venue's own rule, not this crate's — this crate never
implements, bypasses, or has an opinion on ApeX Omni's account
onboarding; it only talks to the public/private REST and WS APIs an
already-onboarded owner account can reach.

## What this crate is

- `config` — testnet-by-default REST/WS URLs.
- `public`/`ws_public` — tickers, instruments, funding; no key, no
  auth header.
- `private`/`ws_private` — the REST/WS envelope auth (an ApeX-issued
  API key/secret, HMAC-SHA256) *and* the hand-off to `signer` for the
  owner's own order-content authorization. See `src/private.rs`'s
  module doc comment for the full split between these two distinct
  secrets.
- `orders` — `types::Mode::Paper`/`types::Mode::Replay` synthesize a
  fill locally and never make an HTTP call; `types::Mode::Live` must
  pass `guard_live_submit` (idempotency, kill switch, `policy::Caps`,
  `policy::Budget`) before `ApexPrivateClient::submit_order` is ever
  reached.
- `rate` — the three documented ApeX Omni budgets (600 public
  requests/60s; 300 private POST/60s; 600 private GET/60s), each its
  own `venues::RateLimiters` bucket.
- `funding` — hourly funding accounted into P&L with the same sign
  convention `types::FeeLine` already uses.

## What this crate is not

- Not a wrapper around Axiom, Padre, Photon, BullX, or Fomo (those are
  `venues::links::Terminal`'s job: plain deep links for a human, never
  an API this crate calls).
- Not the place a real `DeniedUntilLegal`-style compliance gate lives,
  if a future task ever adds one — see `tests/no_denied_until_legal.rs`
  and `src/lib.rs`'s own doc comment.
- Not able to read, log, or hold the owner's Solana wallet key at any
  point — every order-content signature is requested from
  `signer::SignerClient`, never computed here.

## Mode safety

`tests/paper_no_http_order.rs` proves end-to-end, against a `wiremock`
server that fails the test if it ever receives a request, that
`types::Mode::Paper` and `types::Mode::Replay` never reach an HTTP call
through this crate's `orders::precheck_submit`. `types::Mode::Live`
without a `LiveOrderGuard` is rejected outright rather than silently
falling back to paper.
