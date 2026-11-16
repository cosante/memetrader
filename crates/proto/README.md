# proto

Rust bindings for memetrader's own `.proto` files, built by `build.rs` at
compile time from the workspace-root `../../protos/` tree. This crate
does not vendor the real Jito or Yellowstone wire formats in full — see
`protos/vendor/jito/README.md` and `protos/vendor/yellowstone/README.md`.
FP-42 (`protos`, stream F) owns completing that tree; this crate's
`build.rs` only needs the three files it compiles today to exist and
parse.

**Do not edit generated code.** Generated modules live under `$OUT_DIR`
and are `include!`-d from `src/lib.rs` — edit the `.proto` source files
under `protos/` instead and rebuild.

## What's real here vs. a documented placeholder

- `protos/internal/events.proto` — real, internal-only shape this crate
  owns outright; not borrowed from any vendor.
- `protos/vendor/jito/bundle.proto` — a hand-written, minimal subset
  modeling Jito's publicly documented bundle-status concept (accepted at
  a slot vs. dropped with a reason). FP-42 replaces this with the actual
  vendored copy of `jito-labs/mev-protos`; `convert_jito.rs` is written
  narrowly enough to re-point at that file's real message names with a
  small diff.
- `protos/vendor/yellowstone/extras.proto` — a frozen fixture shape for
  this crate's own panic-safety test (`tests/geyser_fixture.rs`). The
  real Yellowstone `SubscribeUpdate` proto comes from the official
  `yellowstone-grpc-proto` crate, which `ingest` (FP-10) is specified to
  depend on directly — this crate deliberately does not duplicate that
  dependency, per `protos/vendor/yellowstone/README.md`.

## What this crate never does

No key, seed, or passphrase is ever a field on any message here, and no
`convert_*` function signs, sends, or submits anything — they only
reshape an already-received proto message into (or out of) a plain Rust
type. `ConversionError`'s `Display` text only ever carries a field name
and a short, non-secret reason, never a `Debug` dump of the underlying
proto message, so it is safe to log or surface as a `tonic::Status`
(`error.rs` implements that conversion for a future gRPC service to use).

## Testing

```bash
cargo test -p proto
cargo clippy -p proto --all-targets -- -D warnings
```
