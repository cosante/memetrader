# `types`

Shared domain types for every memetrader crate: modes, intents, P&L, agent
ids, venues, and money.

**Do not add I/O here.** No RPC calls, no file reads, no signer handles, no
network of any kind. If a change needs any of those, it belongs in a
different crate (`rpc`, `storage`, `signer`, ...). This crate exists so
every other crate can share one definition of "what a trade intent is"
without pulling in each other's I/O dependencies.

## What lives here

- `Mode` — owner-selected Replay/Paper/Live setting (defaults to `Paper`).
- `Venue` — `ApexOmni` always means ApeX Omni (`apex.exchange`); see
  `plans/ss-2026-11-15/DECISIONS.md` item 3.
- `TradeIntent` / `PerpIntent` / `LaunchIntent` / `PostIntent` — the typed
  requests an agent produces. Downstream crates turn these into real
  instructions, gated by `risk`, `policy`, `signer`, and the kill switch.
- `PublicPolicyView` — the secret-free, loggable shape of policy caps.
- `ToolResult<T>` — the one response envelope every MCP tool / CLI / API
  call returns (`{ok, state, explanation, would_send, simulation, error}`).
- Money types (`Lamports`, `TokenAmount`, `UsdMicros`) with checked
  arithmetic only — no silent overflow, ever.

See `plans/ss-2026-11-15/claude-tasks/fp-01-types.md` for the full spec.
