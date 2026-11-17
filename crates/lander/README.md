# `lander`

Transaction landing: simulate, sign via the signer client, send via RPC
race and/or Jito, confirm, audit. See `plans/ss-2026-11-15/claude-tasks/fp-14-lander.md`
and `plans/ss-2026-11-15/file-tree/14-lander.md` for the full spec this
crate implements.

## The one fixed order

```text
kill check -> idempotency claim -> policy caps -> sim -> sign -> send -> confirm -> audit
```

`pipeline::run` (the body of `DefaultLander::land`) is the only place
that calls every other step, in this order, every time. A request that
fails the kill check, the idempotency claim, the policy cap check, or
simulation is refused before this crate ever connects to
`signer::SignerClient` — the real trust boundary that can produce a
signature. Outside `types::Mode::Live`, the pipeline stops right after
simulation and never connects to the signer at all.

## C++ is optional; signer and kill always wrap this crate

`cxx_hotpath` (FP-15) does not exist on disk yet. `src/hotpath.rs`
defines a small, feature-gated (`hotpath`, off by default) handoff point
for it: with the feature off (every default build), no C++ is ever
called, by construction — the module's `maybe_send` only ever reaches a
`tracing::debug!` line. With the feature on (today, still a no-op — the
real crate does not exist to call), it logs that the hot path is
requested but unavailable rather than fabricating a `Sent` outcome.
Wiring in a real `cxx_hotpath::HotSend::send` call once FP-15 lands is a
one-line change inside `HotpathHandoff::dispatch`'s `#[cfg(feature =
"hotpath")]` arm.

No matter which path a signed transaction takes — plain RPC race,
Jito, or (once it exists) the hot path — it only ever carries an
already-signed, base64-encoded transaction. `signer::SignerClient` is
the only place in this crate's dependency graph that can produce a
signature, and `kill::KillSwitch` is checked before every attempt. C++,
if it is ever linked in, never sees a key, a `SignRequest`, or anything
`signer` itself owns.

## Why this crate does not depend on `cxx_hotpath` yet

Same documented-deviation convention `simulate` (FP-12, re: `ix` not
existing yet) and `ix` (FP-13, re: `signer`) already used: a crate named
in this task's own spec as a workspace dependency, but not yet built on
disk when this task ran. `src/hotpath.rs`'s shape is deliberately small
so adding the real dependency later is additive, not a redesign.

## Single-signer transactions only, today

`pipeline::run` builds exactly one `solana_sdk::transaction::Transaction`
per land attempt and asks `signer::SignerClient::sign` for exactly one
signature over its compiled message bytes, then fills in
`signatures[0]`. A `LandRequest::built_tx` that compiles to a message
requiring more than one signature is refused with a typed
`LandError::InvalidRequest` rather than silently signing only one of
several required signers. Multi-signer landing (e.g. a counter-party-
signed swap) is a real, named follow-up this crate does not build.

## Jito tip instructions are appended here, not by `ix`

When `LandRequest::plan.jito` is set, `pipeline::run` appends one plain
System Program `Transfer` instruction (built by `tips::build_transfer_ix`,
capped by `policy::Caps::max_tip_lamports` via `tips::capped_tip`) to the
end of `ix`'s already-composed instruction list, then signs and sends
*that* transaction — through the RPC race, through Jito, or both, since
a tip instruction is a completely ordinary `Transfer` that works on any
leader, not Jito-specific magic. Landing strategy (where to send, what
to tip) is this crate's concern; `ix` only ever builds the trade
instructions themselves.

## Honest gaps

- `jito::parse_bundle_status`'s non-empty `getBundleStatuses` `value`
  element shape follows Jito's publicly documented field names
  (`confirmation_status`, `err`, `slot`) but could not be live-verified
  against a real landed bundle in this session (that needs a real send,
  which this task does not do). It returns a typed parse error, never a
  silent guess, on an unrecognized shape.
- `confirm::wait_for_confirmation` only tracks the RPC-race signature.
  A Jito-only bundle's landing status is available via
  `jito::JitoClient::get_bundle_statuses`, but `pipeline::run` does not
  poll it automatically today — left to a caller that wants to.
