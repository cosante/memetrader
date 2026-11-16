# protos

Source `.proto` files compiled by `crates/proto`'s `build.rs`. Edit here,
never the generated Rust under `$OUT_DIR` — that code is regenerated on
every build and any hand edit to it is silently lost.

Vendor policy: official upstream sources only, copied verbatim, with the
exact source URL and the date fetched recorded in that vendor's own
`README.md`. Never hand-edit a vendored file to "fix" it locally — if the
real proto needs something different for us, that is a note in the
README, not a silent patch to the vendored copy.

## Layout

- `internal/` — memetrader's own internal-only message shapes (audit
  events, intents, votes, ledger rows, published alpha). Not vendored
  from anywhere; this is our wire format.
- `vendor/jito/` — Jito Block Engine / searcher protos.
- `vendor/yellowstone/` — notes only. The real Yellowstone geyser proto is
  consumed via the official `yellowstone-grpc-proto` crate, not vendored
  by hand here — see that directory's `README.md`.

## Status (2026-11-17)

`crates/proto` (FP-09) added exactly the minimal subset it needs to build
and test: `internal/events.proto`, `vendor/jito/bundle.proto` (a
hand-written placeholder, not yet the real vendored Jito proto — see
`vendor/jito/README.md`), and `vendor/yellowstone/extras.proto` (a frozen
fixture message, not a Yellowstone message — see
`vendor/yellowstone/README.md`).

The full tree this directory is meant to hold — `internal/intents.proto`,
`internal/votes.proto`, `internal/ledger.proto`, `internal/alpha.proto`,
the real vendored Jito `searcher.proto`/`shared.proto`, `buf.yaml`,
`gen.sh` — is FP-42's job (stream F), not FP-09's. See
`~/products/plans/ss-2026-11-15/claude-tasks/fp-42-protos.md`. Do not treat
the three files that exist today as that task being done.
