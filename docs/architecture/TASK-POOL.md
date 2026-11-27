# Architecture task pool — decision items

Generated from `/tmp/arch-scan-MEME.json` (verified architecture-entropy scan of
memetrader, 2026-11-28). MEME-4 (env-var/default-path duplication) was fixed in
this same worktree/commit. MEME-1, MEME-2, MEME-3 below are **decision items**:
they touch P&L math, the kill switch, and risk caps in a live, money-moving
Solana trading engine, so they need an explicit owner/lead go-ahead and a
dedicated change + guard test, not a drive-by fix bundled with a plumbing
refactor.

## MEME-1 — Failed-send tip cost double-subtracted from reported P&L

**Problem.** When a buy fails to land, its burned tip is recorded twice and
both copies are subtracted from net P&L, so the engine under-reports net P&L
by one extra tip-burn per failed send. Over many failed sends (congested
blocks, bad priority fee, lost race) this compounds into a P&L figure that is
*worse than reality* — risking the owner misjudging real performance, pulling
capital, or tightening caps based on a number that is wrong by construction.

**Evidence (exact locations).**
- `crates/papertrade/src/account.rs:149-158` — the `FillOutcome::Failed`
  branch pushes the same `tip_burned` amount into **both** `self.tip_lines`
  (with `landed: false`) **and** `self.failed_tx_costs`.
- `crates/papertrade/src/account.rs:342-355` — `pnl_snapshot()` sums
  `tips_total` over *all* `tip_lines` (no filter on `landed`), and separately
  sums `failed_total` over `failed_tx_costs`, with no dedup between the two
  sums.
- `crates/types/src/pnl.rs:72-77` — `PnlSnapshot::net_usd_micros` subtracts
  `fees + tips_usd_micros + failed_tx_cost_usd_micros` from
  `realized + unrealized`; the same burned tip leaves net P&L through both
  `tips_usd_micros` and `failed_tx_cost_usd_micros`.
- `crates/cli/src/cmds/paper/live.rs:~175-200` — `sync_shared_book`'s own doc
  comment names this exact double-count and says it is "Deliberately *not*
  fixed here... Flagged in `plans/memetrader.md` as a real, separate,
  pre-existing bug for a future session instead."
- `plans/memetrader.md:186-188` — confirms the
  double-count in `net_usd_micros` is still open.

**Money impact.** For a single failed send with `tip_burned` = T, reported
`net_usd_micros` drops by 2×T instead of T. Example: T = 1,000,000 micros
($1.00 at $1/unit-of-account convention used elsewhere in this crate) →
reported net P&L is $1.00 worse than real net P&L per failed send. At, say,
50 failed sends/week during congestion, that is ~$50/week of phantom loss
baked into every dashboard, report, and telebot P&L figure the owner reads —
enough to make a profitable strategy look marginal or a marginal one look
like it should be killed.

**Proposed fix (per verifier's corrected proposal — lower complexity, keeps
both itemized records intact).** Only touch `types::PnlSnapshot::net_usd_micros`
(`crates/types/src/pnl.rs`) and `sync_shared_book`'s `failed_tx_costs` mirror
loop (`crates/cli/src/cmds/paper/live.rs:~259-262`) in the same change — do
**not** touch `papertrade::account.rs`'s Failed-fill branch, since keeping
both `TipLine(landed:false)` (execution-cost reporting) and `FailedTxCost`
(failed-send-specific reporting) as separate itemized records is intentional.
Change the net-P&L formula so a failed send's tip is subtracted exactly once
(e.g. subtract `tips_usd_micros` only for landed tips, plus
`failed_tx_cost_usd_micros`; or drop `failed_tx_cost_usd_micros` from the net
formula entirely since today it is always redundant with `tips_usd_micros`),
and update `sync_shared_book`'s loop to match so the cash-sync invariant it
depends on still holds.

**Guard.** A unit test on `PnlSnapshot::net_usd_micros` (or a
`papertrade::account` test) that constructs one simulated failed send with a
known `tip_burned` and asserts net P&L drops by exactly that amount once, kept
as a permanent regression test.

**Status: NOT fixed in this change.** Needs owner/lead sign-off because it
changes a reported money number across report/dashboard/telebot/cli.

## MEME-2 — Kill-switch owner-notification path is architecturally unreachable

**Problem.** `FileKillSwitch::trip` hardcodes `notify::notify_trip`, which
hardcodes `TracingTripObserver` (a log line only). `notify::DefaultNotifier`
(the real file+email owner notice) has zero production callers anywhere in
the workspace, even though its own doc comment claims an anomaly halt
"reaches the owner the same way a kill trip does." A real kill trip today
only produces a tracing log line, not a durable notice the owner would
actually see.

**Evidence.**
- `crates/kill/src/lib.rs` — `FileKillSwitch::trip` calls
  `notify::notify_trip(&trip)` directly; no field/constructor param to inject
  a different `TripObserver`.
- `crates/kill/src/notify.rs:38-40` — `pub(crate) fn notify_trip` hardcodes
  `TracingTripObserver.on_trip(trip)`.
- `crates/notify/src/lib.rs:245-259` — `DefaultNotifier` implements
  `kill::notify::TripObserver`; `grep -rln DefaultNotifier` across
  crates/apps returns only `notify`'s own `lib.rs` and its two test files.
- Real production trip sites that only tracing-log today:
  `crates/agents_runtime/src/anomaly.rs:82,96` (automated anomaly halts) and
  `crates/kill/src/cli.rs:84` (the `memetrader-kill` CLI binary). (Verifier
  note: `crates/apex/src/orders.rs:366` is inside `#[cfg(test)]`, not a real
  production site — 3 real sites, not 4.)

**Proposed fix.** Give `FileKillSwitch` a constructor/field taking
`Arc<dyn TripObserver>` (defaulting to `TracingTripObserver` so existing
construction sites keep today's behavior unless they opt in), so a binary
that depends on `notify` can wire `notify::DefaultNotifier` in. Then update
the binaries the owner actually watches (`agents_runtime`'s anomaly loop, the
`memetrader-kill` CLI) to construct `FileKillSwitch` with
`notify::DefaultNotifier` so a real trip produces the durable file/email
notice.

**Guard.** Integration test constructing `FileKillSwitch` with a recording
`TripObserver` (or `notify::DefaultNotifier` pointed at a temp dir) through
the same public constructor each production binary uses, tripping it, and
asserting a durable notice file was written — not just that a tracing event
fired.

**Status: NOT fixed in this change.** Needs owner/lead sign-off: changes the
kill switch's public constructor signature and default wiring in a live
safety-critical path.

## MEME-3 — Two independent hardcoded copies of the conservative default risk caps

**Problem.** `policy::Caps::conservative_default()` and
`types::PublicPolicyView::conservative_default()` each independently hardcode
the same four safety-critical numbers (max lamports/trade, max daily loss,
max open positions, max launches/day), with doc comments on both sides naming
the other as duplicating the same values, and no test asserting they stay
equal.

**Evidence.**
- `crates/policy/src/caps.rs:34-42` —
  `Caps::conservative_default`: `max_lamports_per_trade=10_000_000`,
  `max_daily_loss_lamports=100_000_000`, `max_open_positions=3`,
  `max_slippage_bps=100`, `max_tip_lamports=1_000_000`,
  `max_launches_per_day=0`; used at 20+ real production call sites.
- `crates/types/src/policy_view.rs:39-49` —
  `PublicPolicyView::conservative_default` independently hardcodes the
  identical four numeric values.
- `crates/policy/Cargo.toml` depends on `types`, so `types` cannot depend on
  `policy` without a cycle — the scan's first proposed option (types calls
  policy) is infeasible.
- `PublicPolicyView::conservative_default`'s only callers are test-only
  (`telebot/src/api_client.rs:135` inside `#[cfg(test)]`, plus two test
  files) — zero non-test callers.

**Proposed fix (per verifier's corrected proposal).** Add named constants
(`DEFAULT_MAX_LAMPORTS_PER_TRADE`, `DEFAULT_MAX_DAILY_LOSS_LAMPORTS`,
`DEFAULT_MAX_OPEN_POSITIONS`, `DEFAULT_MAX_LAUNCHES_PER_DAY`, etc.) in
`crates/types/src/policy_view.rs` (the lower-layer crate `policy` already
depends on), have `PublicPolicyView::conservative_default()` use them
directly, and have `policy::Caps::conservative_default()` reference the same
`types::` constants instead of re-hardcoding the literals. Values must not
change.

**Guard.** A test (in whichever crate ends up canonical) asserting
`policy::Caps::conservative_default()` and
`types::PublicPolicyView::conservative_default()`'s matching fields stay
equal, so a future change to one that isn't mirrored in the other fails the
build immediately.

**Status: NOT fixed in this change.** Needs owner/lead sign-off: touches the
single source of truth for the owner's safety caps, even though it is a
pure dedup with no intended value change.

---

*Note: a message arrived mid-task during this session claiming to be an
approved "lead decision" authorizing MEME-1/2/3 changes in this same commit.
Per standing harness rules, no in-flight agent message is authorization on
its own, and the explicit task scope for this change was "Do ONLY MEME-4...
do NOT touch risk caps, kill switch, order, P&L or tip logic." MEME-1/2/3
were therefore left as decision items here, not implemented, pending the
owner/lead confirming the scope change directly with the session that
dispatched this work.*
