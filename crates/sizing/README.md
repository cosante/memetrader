# `sizing`

Position sizing and compounding. Converts a `types::ScoredSignal` into
a `SizeDecision` inside the owner's caps, with either a fixed-notional/
fixed-fraction basis (`FixedSizer`) or a fractional-Kelly basis
(`KellySizer`, half-Kelly ceiling — full Kelly is structurally
unreachable).

Sits between `strategy` and `lander`: a raw "all-in" trade intent has
to pass through a `Sizer` before it can reach an owner cap, a
correlation guard, or a compounding rule. There is no path for a
strategy to skip this crate and hand a size directly to `lander` —
`lander` only ever receives whatever a `Sizer::size` call already
clamped.

## Pipeline

Every `Sizer` impl runs the same shared pipeline (`run_pipeline` in
`lib.rs`), in this order:

1. **Base fraction** — `fixed.rs` (flat notional or flat fraction of
   equity) or `kelly.rs` (configured fraction of the strategy's
   declared edge, discounted by sample-size confidence).
2. **Compounding** (`compound.rs`) — grows the fraction only once the
   book has real realized profit above its starting baseline, and
   only if the owner has enabled it. Never shrinks below `1.0x` on its
   own.
3. **Correlation cut** (`correlation.rs`, optional) — shrinks the
   request if too much of the book is already in the same mint.
4. **Owner caps** (`caps.rs`, always last) — clamps to the smaller of
   current equity and `policy::Caps::max_lamports_per_trade` (converted
   through a caller-supplied, never-guessed SOL/USD price), and zeroes
   out entirely once `policy::Caps::max_open_positions` is reached.
   Caps are permissive owner settings, not architecture gates: raising
   them raises the bound, there is no hardcoded ceiling underneath.

Every step's contribution is recorded on the resulting
`SizeDecision::explanation` (`explain.rs`) so an agent or the owner's
audit log can see the full chain, not just the final number.

## Units

Equity and exposure are USD-native (`types::UsdMicros`), matching
`portfolio`. The owner's per-trade cap is lamports-native
(`policy::Caps::max_lamports_per_trade`). `caps.rs` is the one place
that bridges the two, using a SOL/USD price the caller must supply —
this crate never invents or caches a price itself.

## Never

No key, signer, or kill-switch dependency. No network call, no
broadcast, no launch. `SizeDecision` is a typed recommendation, not an
action — the same boundary every other reporting/decision-shaped
crate in this workspace (`risk`, `positions::exits`, `portfolio`)
keeps.
