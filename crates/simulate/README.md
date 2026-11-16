# `simulate`

Local and RPC simulation of a trade before any real send. Per
`plans/ss-2026-11-15/claude-tasks/fp-12-simulate.md`: **every mutating MCP
tool in this workspace must call this crate, or explicitly no-op** — no
tool should ever hand a signed transaction straight to `rpc::send_transaction`
without first going through `DefaultSimulator::simulate` (or documenting,
inline, exactly why it skipped it).

## What this crate actually does

1. Runs `rpc::simulateTransaction` against the caller's already-built,
   base64-encoded transaction (`rpc_sim.rs`).
2. Reads whatever amount actually moved out of the simulation's own
   returned logs, by decoding a real Anchor event (`decode::PumpTradeEvent`
   for pump.fun/PumpSwap, `decode::JupiterSwapEvent` for Jupiter) — not a
   guess, not the caller's own claimed amount.
3. Compares that realized amount against the caller's expected amount and
   `max_slippage_bps` (`slippage.rs`).
4. Itemizes priority fee / Jito tip / venue fee into named lamport lines
   (`fees.rs`) — no price oracle exists in this workspace yet, so this
   stays in lamports; a USD conversion is a later crate's job
   (`report`/`promote`).
5. Optionally simulates a caller-supplied sell-back transaction and
   classifies whether it actually moved tokens back out, to flag a
   honeypot mint (`honeypot.rs`).
6. Folds all of the above into one `SimReport` with a `WouldSend`
   decision (`report.rs`, `lib.rs`).

## Deliberate deviation from the FP-12 spec: no `ix` dependency

The FP-12 task doc and file-tree doc both list `ix` as a workspace
dependency. `ix` (FP-13) does not exist yet in this workspace, and this
crate does not need it: `SimRequest::signed_tx_base64` is an
already-built transaction from wherever one exists (today, only this
crate's own test fixtures; eventually `ix`/`lander`). This crate only
ever simulates and inspects bytes — it was never going to call
`ix::IxBuilder` itself. Depending on `ix` now would be a premature
coupling with no real code behind it. If/when `ix` lands, nothing here
needs to change; a caller just starts passing it transactions `ix` built
instead of a fixture.

## Deliberate deviation: no caller-facing sig-verify toggle

The file-tree doc's purpose line for `rpc_sim.rs` says "RPC
simulateTransaction with sig-verify off/on options." `rpc::simulate`
(FP-08, already shipped and tested) always sends
`{"sigVerify": false, "replaceRecentBlockhash": true}` — the standard
preflight pattern (a stale blockhash should never fail a sanity check).
Adding a real `sigVerify: true` path means changing `rpc::simulate`
itself, an already-shipped, already-tested crate, for a feature nothing
downstream calls yet. Left as a named, not hidden, follow-up — see
`src/rpc_sim.rs`'s doc comment for the exact change needed when a real
caller wants it.

## Honesty about `honeypot.rs` coverage

Only pump.fun/PumpSwap and Jupiter have a real decoded on-chain event
this crate can check a sell-back against today. Raydium and Meteora
sells return `HoneypotVerdict::VenueUnsupported` — never a guessed
"sellable". See `src/honeypot.rs`'s module doc comment.

## What this crate never does

- Never calls `rpc::send_transaction` — only `simulate_transaction`
  (read-only preflight).
- Never reads, logs, or touches a real key.
- Never raises a policy cap, clears the kill switch, or exports the
  keystore.
- `local::FixtureBank` is not a BPF VM — it only replays a canned
  `rpc::SimResult` the caller registered ahead of time, for a
  deterministic dev/test loop with no network at all.
