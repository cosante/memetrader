# `ingest`

Market data ingest for memetrader (workspace crate #10 of 38, stream B).
Watches pump.fun/pump.fun AMM/Raydium/Meteora/Jupiter plus owner-configured
accounts and copy-trade ("mentorship") wallets, filters to the owner's own
venue/program allowlist, normalizes vendor frames into `PoolUpdate`/
`TradeUpdate`, and fans them out to whatever downstream consumer (future
`decode`/`alpha`/`copy_trade` crates, or a `storage::Store` raw-tick sink)
registers as an `EventSink`.

## Transports, in preference order

1. **Yellowstone gRPC** (`geyser.rs`, behind `--features grpc`) — real,
   low-latency push, but it needs a paid Yellowstone endpoint. **Paid
   gRPC is an owner cost decision, never defaulted on.** The `grpc`
   feature is off by default so a plain `cargo build -p ingest` never
   even pulls `yellowstone-grpc-client`/`-proto` in.
2. **Standard WebSocket `logsSubscribe`** (`wss.rs`) — **free and
   first-class.** This is what every default build and every test in
   this crate actually exercises. One subscribe request per watched id
   (the standard pubsub protocol's `mentions` filter only accepts one
   pubkey per request), on one connection, with full-jitter reconnect
   (`backoff.rs`) that resubscribes with the exact same filter.
3. **Polling** (`poll.rs`) — the last resort for an endpoint that offers
   neither of the above (a plain HTTP-only public RPC). Polls each
   explicitly watched account via `rpc::AccountFetcher` on an interval
   and reports a lamports change. See that module's own doc comment for
   the honest limit on what a poll alone can tell you (lamports, not a
   decoded reserve).

`select_transport` (in `lib.rs`) picks between these purely from
`IngestConfig`, with no network call — gRPC only when the `grpc` feature
is compiled in *and* an endpoint is configured, else WSS when a WS URL is
configured, else poll.

## What this crate does **not** do

- **No raw instruction/account-layout decode.** Resolving a transaction's
  exact SOL/token amounts, or a watched *program's* mint for a given
  trade, needs either a follow-up transaction fetch or a real Borsh parse
  of pump.fun's anchor event log — both out of scope for `ingest`
  (`decode`, FP-11, not a dependency of this crate). `ingest` detects buy/
  sell/create from pump.fun's own plain-text instruction-tag log line
  (`"Program log: Instruction: Buy"`, emitted unconditionally on every
  invocation — a real, documented technique, not a guess at a binary
  layout) and resolves a mint only when the matched watch is a specific
  per-mint `AccountWatch` the owner configured. See `normalize.rs`'s
  module doc for the full reasoning.
- **No real send, no key, no kill-switch access.** This crate only reads
  public market data. Nothing here signs, submits, or even sees a key —
  `signer`/`policy`/`kill` are the only crates with that trust boundary,
  and `ingest` does not depend on any of them.
- **No hardcoded mainnet program ids.** The owner states every watched
  program id and its venue explicitly via `INGEST_PROGRAMS`
  (`"<id>:<venue>"` CSV) — baking in a possibly-wrong well-known address
  risks silently dropping everything (`filter.rs`) or silently trading
  the wrong venue's signals, so this crate never guesses one.

## Configuration (env vars, see `config.rs`)

| Var | Format | Meaning |
|---|---|---|
| `INGEST_PROGRAMS` | `"<id>:<venue>"` CSV | Programs to watch, each tagged with its venue. |
| `INGEST_ACCOUNTS` | `"<account>\|<venue>\|<mint>"` CSV | Specific pool/bonding-curve accounts, each tagged with the venue and mint it trades. |
| `INGEST_MENTORSHIP_WALLETS` | plain CSV | Copy-trade wallets to watch. |
| `INGEST_WS_URL` | a `wss://` URL | The free WSS transport's endpoint. |
| `INGEST_GRPC_URL` / `INGEST_GRPC_X_TOKEN` | URL / token | The paid gRPC transport's endpoint (`grpc` feature only). |

## Testing

`cargo test -p ingest` runs entirely against local mock servers/fixtures
— never a real mainnet or devnet endpoint. `cargo test -p ingest
--features grpc` additionally compiles `geyser.rs` against the real
`yellowstone-grpc-client`/`-proto` crates (its unit tests check request-
building and frame-normalizing logic only; there is no free way to stand
up a real Yellowstone server for CI).
