# `cxx_hotpath`

Optional C++ hot paths via [`cxx`](https://cxx.rs): TPU send of
already-signed bytes, shred/geyser frame decode, SIMD tick batching.
See `plans/ss-2026-11-15/claude-tasks/fp-15-cxx_hotpath.md` and
`plans/ss-2026-11-15/file-tree/15-cxx_hotpath.md` for the full spec
this crate implements.

## The hard rule: C++ never receives key material

Every function this crate's C++ sources expose takes only one of three
shapes of data, all of it public or already-processed by the time it
reaches here:

- **Already-signed transaction wire bytes** (`SignedBytes`, a plain
  `bytes::Bytes`) — signing has already happened in `signer`
  (`crates/signer`, the real trust boundary) before this crate ever
  sees anything. This crate has no workspace dependency on `signer` or
  `keystore` at all (see `Cargo.toml`: only `types`/`logredact`), so
  there is no code path, feature on or off, by which a key could reach
  the C++ side.
- **Raw shred/geyser frame bytes** (`ShredFrame`'s input) — public
  network wire data, not a key.
- **Plain trade prices** (`Batch`'s input, a `&[f64]`) — public market
  data, not a key.

`tests/no_secret_symbols.rs` checks this holds both at the C++
source-text level (every build) and at the compiled-object-symbol
level (under the `native` feature): no `cpp/*.{cpp,h}` or
`include/*.h` file ever mentions `keystore`'s or `signer`'s API
surface, and no compiled symbol does either.

## Feature-gated by design

`native` (off by default — see `Cargo.toml`) is the one switch that
turns on real C++:

| | `native` off (default) | `native` on |
|---|---|---|
| `build.rs` | compiles/links nothing | runs `cxx_build` over `cpp/*.cpp`, links a static lib |
| `mod bridge` (`#[cxx::bridge]`) | not compiled at all | compiled |
| `HotSend::send_signed`/`cache_*` | `Err(HotpathError::NotCompiled)` | real raw-UDP send / leader-cache lookup |
| `ShredParser::parse` | `Err(HotpathError::NotCompiled)` | real frame parse |
| `TickBatcher::batch` | real [`scalar_batch`] result (always correct, not a stub) | real C++ reduction, cross-checked against `scalar_batch` by `tests/batch_matches_scalar.rs` |

`cargo build/test/clippy/fmt --workspace` (the default feature set)
never needs a C++ toolchain. `cargo test -p cxx_hotpath --features
native` builds and exercises the real C++ paths.

## Two documented, not hidden, deviations from a literal reading of the spec

1. **`cpp/tpu_quic_send.cpp` sends over plain UDP, not QUIC.** The real
   Solana TPU ingest protocol in production today is QUIC
   (ALPN `solana-tpu`), which needs a real QUIC implementation
   (`quiche`/`msquic`/similar) — handshake, stream framing, 0-RTT,
   congestion control — to speak correctly. No QUIC library is in this
   task's external-crate list (only `cxx`/`thiserror`/`bytes`, all
   Rust-side), so writing one from scratch here would be exactly the
   kind of silently-wrong "fake-real" protocol implementation this
   project's own conventions forbid. `send_signed_bytes_udp` instead
   does a real, test-verified raw UDP datagram send — a real, honest,
   narrower thing, not a QUIC client. A real QUIC-framed sender is a
   named, unbuilt follow-up once a QUIC library is added to this
   crate's dependency list.
2. **`ShredFrame`'s wire format is this crate's own, not Solana's real
   turbine shred or geyser-plugin protobuf format.** Both of those
   real formats are specified in crates this task does not depend on
   (`proto`, FP-09's protobuf bindings) or are not specified anywhere
   in this task at all. Rather than reimplement a partial, likely-wrong
   subset of either and call it "real", `cpp/shred_decode.h` documents
   and `cpp/shred_decode.cpp` implements a small, fully-specified frame
   format this crate owns end to end (8-byte slot, 4-byte index,
   1-byte kind, then payload — see that header's doc comment).
   Mapping this onto the real wire bytes is a named, unbuilt follow-up
   for whichever crate first needs it.

Both are the same documented-deviation convention `simulate` (FP-12),
`ix` (FP-13), and `lander` (FP-14) already used for a workspace
dependency named in a spec before it existed, or a protocol detail a
task's own dependency list could not actually support.

## No `#![forbid(unsafe_code)]`

Every other crate in this workspace forbids `unsafe_code` at the crate
root. This one cannot: `cxx::bridge`'s macro-expanded code (present
only under `feature = "native"`) uses `unsafe` internally to cross the
FFI boundary, and a crate-level `forbid` cannot be locally overridden
even by the macro's own `#[allow(..)]`. See `src/lib.rs`'s doc comment
for the full reasoning — the actual hard invariant this crate enforces
is "never sees keys", not "no unsafe Rust", and that invariant is
checked structurally (every public function's input type) and by
`tests/no_secret_symbols.rs`, not by `#![forbid(unsafe_code)]`.
