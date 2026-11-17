# launch

Official launchpad create/claim builders and launch fee accounting.
First pad: pump.fun.

**Public launches need the disclosure pack; hidden bundles are
refused.** `manifest::LaunchManifest::validate` (via `ManifestValid`)
hard-refuses to build a `create` instruction unless the manifest
explicitly discloses its team allocation (even if that allocation is
zero — "never disclosed" and "disclosed as zero" are different states,
see `tests/manifest_required.rs`), acknowledges "not an investment",
and — for a public launch (`is_public: true`) — carries a real
disclosure URL. Cosante is not a storefront for any of this: nothing in
this crate builds a post, and `social`'s own `cosante.rs` independently
refuses to let @cosanteshills mention a specific memetrader launch.

## Per-pad status

| Pad | `build_create` | Source |
| --- | --- | --- |
| pump.fun | real instruction, via `ix::pump_create` | npm `rckprtr/pumpdotfun-sdk` IDL, fetched 2026-11-17 |
| Raydium LaunchLab | `VenueUnsupported` (real gap) | `ix::raydium`'s own doc comment — `create`/`initialize` not independently verified |
| Meteora DBC | `VenueUnsupported` (real gap) | `ix::meteora`'s own doc comment — DBC/DAMM create/swap not independently verified |

`claim::build_claim` is `VenueUnsupported` for **every** pad today — no
pad in this workspace has an independently-verified on-chain fee-claim
instruction layout yet. Re-check: once a future `ix` task adds a real
claim builder for any pad, wire it in here; nothing else in this
crate's public API needs to change.

## Two documented deviations from FP-25's own spec

1. **No `monetization` dependency.** FP-25 names `monetization`
   (FP-29) as a dependency; FP-29 names `launch` right back — a real
   two-crate cycle. This crate writes its own `"creator_fees"`
   *expected* ledger line directly via
   `storage::Store::append_ledger_row` (see
   `record_expected_creator_fee`); `monetization` reads the same
   `ledger` table back out. See `plans/memetrader.md`'s 2026-11-18
   entry.
2. **`launchlab`/`dbc` never guess a byte layout** — both mirror the
   same, already-documented gap in `ix` itself with a typed
   `LaunchError::VenueUnsupported`, never a fabricated instruction.

## Hard bounds

No key, signer, or kill-switch dependency anywhere in this crate. No
function here signs, sends, or broadcasts anything — every public
function returns an *unsigned* `ix::IxBundle`/`claim::ClaimIx`, or a
typed refusal. `cap::check_launch_cap` only ever reads
`policy::Caps::max_launches_per_day` (default 0); there is no function
anywhere in this crate's public API that could raise it.
