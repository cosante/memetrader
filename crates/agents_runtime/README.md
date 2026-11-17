# `agents_runtime`

Claude Code and Grok Bot both use this crate. Every mutating call
either agent makes is meant to go through `AgentRuntime::guard` first,
in this order:

1. **Identity** (`identity.rs`) — a claimed `AgentId` not on the
   trusted allowlist (`IdentityGuard::standard()`: Claude Code + Grok
   Bot only) is refused outright.
2. **Idempotency** (`idempotency.rs`, backed by `storage`, FP-07) — a
   retried call with the same key returns `GuardDecision::Replay`
   rather than re-running anything.
3. **Dry-run** (`dry_run.rs`) — a missing `dry_run` is `true`;
   executing (`Some(false)`) also requires `types::Mode::Live`.
4. **Vote agreement** (`votes.rs`) — if the call carries a
   `VoteRequirement`, enough distinct agents must already have an
   active, approving vote on the same `types::IntentHash`.
5. **Quota** (`quotas.rs`) — checked and, only if it passes, recorded
   last, so a call refused earlier never consumes the agent's daily
   allowance.

`anomaly.rs` watches denial/error rates and trips `kill::KillSwitch`
(as an `AutomatedTrip` labeled `"agents_runtime"`) on a spike — the
guard pipeline itself never clears a trip; this crate does not enable
the `owner-unkill` feature anywhere.

`playbook.rs` is pure data for a future `mcp_server` (FP-34) resource,
describing which guardrails apply to which `ActionKind`.

## Known limitation

`QuotaTracker`'s per-agent counters are process-local (reset on
restart), not persisted — out of this task's scope. A future
`storage`-backed quota table could be added without changing
`AgentRuntime`'s public API.
