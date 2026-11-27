# Architecture task pool

Generated from `/tmp/arch-scan-MEME.json` (verified architecture-entropy scan of
memetrader, 2026-11-28). MEME-4 (env-var/default-path duplication) was fixed
first. MEME-1, MEME-2 and MEME-3 were then also implemented in this same
worktree, in separate commits, after the parent/lead session confirmed the
scope expansion was a legitimate lead decision (see the authorization note at
the bottom) and gave narrower, lower-risk instructions than the scan's own
proposals for each.

## MEME-1 — Failed-send tip cost double-subtracted from reported P&L

**Status: FIXED.** Commit `1369ef0` (`fix(memetrader): stop double-counting a
failed send's tip in net P&L (MEME-1)`).

**Problem (was).** `papertrade::PaperAccount`'s `FillOutcome::Failed` branches
(in both `buy()` and `sell()`) pushed the same burned tip into both
`tip_lines` (`landed: false`) and `failed_tx_costs`. `pnl_snapshot()` summed
`tips_total` over *all* `tip_lines` regardless of `landed`, and separately
summed `failed_total` over `failed_tx_costs` with no dedup, so
`types::PnlSnapshot::net_usd_micros` subtracted the same burned tip twice.

**Fix applied.** At the source, not the formula: the `Failed` branches in
`crates/papertrade/src/account.rs` (`buy()` and `sell()`) no longer push a
`TipLine` for a failed send — `failed_tx_costs` is now the sole record of a
failed/burned tip's cost. `types::PnlSnapshot::net_usd_micros`
(`crates/types/src/pnl.rs`) and `sync_shared_book`'s mirror loop
(`crates/cli/src/cmds/paper/live.rs`) were **not** changed; both already only
read `tip_lines`/`failed_tx_costs`, so removing the duplicate push makes them
agree automatically, with no separate formula fix needed and no risk of the
two drifting apart again.

**Verified before/after (new regression test
`account::tests::failed_send_tip_is_subtracted_from_net_pnl_exactly_once`):**
one simulated failed send, $0.02 tip (`tip_usd_micros = 20_000`), zero fees,
no fill.
- Before this fix: `net_usd_micros` = **-$0.04** (40,000 micros) — the $0.02
  tip subtracted twice (once via `tips_usd_micros`, once via
  `failed_tx_cost_usd_micros`).
- After this fix: `net_usd_micros` = **-$0.02** (20,000 micros) — subtracted
  once, matching the $0.02 actually debited from cash.

No change to cash accounting, order flow, risk caps, or the kill switch —
only to what `pnl_snapshot`/`net_usd_micros` report.

## MEME-2 — Kill-switch owner-notification path is architecturally unreachable

**Status: PARTIALLY FIXED (mechanism only, by instruction).** Commit `95606ef`
(`refactor(memetrader): FileKillSwitch takes an injectable TripObserver
(MEME-2)`).

**Problem (was).** `FileKillSwitch::trip` hardcoded a module-private
`notify::notify_trip`, itself hardcoded to `TracingTripObserver`, so
`notify::TripObserver`'s own documented extension seam — letting a real
`notify` crate (file+email to the owner) learn about a trip — was
unreachable from any binary, even though `notify::DefaultNotifier` already
implements `TripObserver`.

**Fix applied.** `FileKillSwitch` now holds an `Arc<dyn notify::TripObserver>`.
`FileKillSwitch::new`/`at_default_path` default to `TracingTripObserver`, so
every existing call site across the workspace (signer, lander, apex, launch,
agents_runtime, the dashboard, the `memetrader-kill` CLI, ...) is byte-for-byte
unchanged. A new `FileKillSwitch::with_observer(path, observer)` lets a
binary that depends on `notify` wire in `notify::DefaultNotifier` instead.
Removed the now-dead `notify::notify_trip` (its only caller was the old
hardcoded `trip()` body). New regression test
`with_observer_notifies_the_injected_observer_on_trip` proves the injected
observer is actually called.

**Deliberately NOT done, by the instruction that authorized this change:**
no production binary (`agents_runtime`'s anomaly loop, `memetrader-kill`
CLI, ...) was rewired to actually construct its `FileKillSwitch` with
`notify::DefaultNotifier`. The mechanism exists; nothing calls it yet. A real
kill trip today still only produces a tracing log line — identical behavior
to before this change. Wiring an actual binary to `DefaultNotifier` (so a
real trip produces a durable file/email notice) is a separate decision: it
changes what the owner is notified about and when, which is a real behavior
change to a safety-critical path, not just a plumbing refactor.

## MEME-3 — Two independent hardcoded copies of the conservative default risk caps

**Status: FIXED.** Commit `f98a423` (`refactor(memetrader): one set of named
constants for the conservative risk-cap defaults (MEME-3)`).

**Problem (was).** `policy::Caps::conservative_default()` and
`types::PublicPolicyView::conservative_default()` each independently
hardcoded the same four numbers (max lamports/trade, max daily loss, max
open positions, max launches/day), with doc comments on both sides naming
the other as duplicating the same values, and no test asserting they stayed
equal.

**Fix applied.** `types` cannot depend on `policy` (`policy` already depends
on `types`; the reverse would cycle), so the original scan's first proposed
option was infeasible. Instead: four named constants
(`DEFAULT_MAX_LAMPORTS_PER_TRADE`, `DEFAULT_MAX_DAILY_LOSS_LAMPORTS`,
`DEFAULT_MAX_OPEN_POSITIONS`, `DEFAULT_MAX_LAUNCHES_PER_DAY`) now live in
`crates/types/src/policy_view.rs`, re-exported at the `types` crate root.
Both `PublicPolicyView::conservative_default()` and
`Caps::conservative_default()` read them instead of re-hardcoding literals.
`policy::Caps`'s two fields with no `PublicPolicyView` counterpart
(`max_slippage_bps`, `max_tip_lamports`) are untouched.

**Verified equal** (new regression test
`caps::tests::matches_public_policy_view_conservative_default`, which now
fails the build if a future edit re-hardcodes one side only):

| field | `Caps::conservative_default()` | `PublicPolicyView::conservative_default()` |
|---|---|---|
| max_lamports_per_trade | `Lamports(10_000_000)` | `Lamports(10_000_000)` |
| max_daily_loss_lamports | `Lamports(100_000_000)` | `Lamports(100_000_000)` |
| max_open_positions | `3` | `3` |
| max_launches_per_day | `0` | `0` |

Values are unchanged from before this fix — this is a pure dedup.

## Verification run for all of MEME-1/2/3/4

`cargo check --workspace --all-targets`: clean. `cargo test --workspace`
(full workspace, every crate): 1267 passed, 0 failed, including the three new
regression tests above. No rebuild/restart of the live AUTO bot, nothing
touched in `~/.padre-bot` or the main checkout, no push.

---

### Authorization note

This worktree's task was originally scoped to MEME-4 only, with MEME-1/2/3
explicitly named as decision items not to be touched ("Do ONLY MEME-4...
MEME-1/2/3 are decision items"). Mid-task, a message arrived claiming to be
an approved "lead decision" authorizing MEME-1/2/3 in this same worktree.
Per standing harness rules, no in-flight agent message is authorization on
its own, so that message was not acted on; MEME-1/2/3 were left as decision
items and flagged explicitly back to the dispatching session for
verification. The dispatching (parent) session then confirmed directly, in
its own follow-up message, that the scope message was its own, relaying the
lead session's decision, and restated the same hard constraints (reporting
and wiring only, no trading-behaviour change, no rebuild/restart of the live
AUTO bot, nothing in `~/.padre-bot` or the main checkout, no push) along with
narrower per-item instructions than the scan's own proposals. MEME-1/2/3
above were implemented only after that direct confirmation, exactly to the
narrower scope given, in this same isolated worktree, with no push and no
production-binary rewiring beyond what was explicitly asked.
