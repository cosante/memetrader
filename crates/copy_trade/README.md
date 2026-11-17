# copy_trade

We copy on-chain; we do not wrap a terminal's private copy API.

`copy_trade` watches `ingest`'s real on-chain trade feed for a fill
from an owner-allowlisted [`leaders::LeaderWallet`] and mirrors its
*side and mint* into our own, independently sized, paper-mode intent —
never the leader's size, never a real send. This is a different path
than `strategy::copy::CopyStrategy`, which does the same allowlist +
mirror decision *inside* `strategy::engine::DefaultEngine`'s tick loop
over a full `StrategyContext`; this crate is the standalone,
ingest-event-to-intent path FP-28 asks for, with no `StrategyContext`
required to use it.

## The flow

1. [`DefaultCopyEngine::consider`] checks `trade.trader` against the
   owner's [`LeaderAllowlist`] — unknown wallets are dropped silently,
   every time.
2. [`map::map_leader_trade_to_intent`] builds a `types::ScoredSignal`
   at full confidence (the leader's fill already happened on-chain —
   there is no prediction left to score) and hands it to whatever
   `sizing::Sizer` the owner configured. `sizing` applies the owner's
   *own* caps and compounding state, so a whale leader wallet can never
   force an out-of-policy size onto us.
3. A `sizing`-capped-to-zero result (no caps room) is a real `None`,
   never a fabricated minimum-size intent.
4. The resulting `types::TradeIntent` is always `types::Mode::Paper`.
   This crate never upgrades a mirrored trade to `Mode::Live` on its
   own.

[`map::pump_curve_already_migrated`] is a small guard a caller can run
before calling `consider` for a `types::Venue::Pump` trade: once a
`decode::PumpCurve` snapshot says the bonding curve already migrated,
mirroring onto `Venue::Pump` would route against a venue that no
longer exists for that mint.

## The subscription module (default off)

[`subscription::activate`] is the flip side: letting a stranger pay to
copy *us*. It is fully wired and compiles, and it structurally refuses
to produce an active `Subscription` unless the owner has set
`policy::MonetizationFlags::copy_trade_subscriptions_enabled = true` in
`POLICY.toml` by hand — there is no agent-facing or MCP function
anywhere in this crate (or any other) that can flip that flag itself.

## What this crate will never do

- Never reads, logs, or holds a key — no dependency on
  `keystore`/`signer` at all.
- Never signs or sends a transaction. It only produces a
  `types::TradeIntent`; the real send still goes through `ix`/`lander`
  elsewhere, under the owner's policy and the kill switch.
- Never wraps a terminal's private copy-trade API (Axiom, Padre,
  Photon, BullX, Fomo) — every leader trade this crate reacts to came
  from `ingest`'s own on-chain observation.
