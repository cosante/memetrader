# promote

This is how research becomes money without a human click on every change.

`alpha::publish` already gates a candidate on walk-forward IC and
leakage. `backtest`/paper trading already proves it out against real
(or real fixture) ticks. `promote` is the one crate standing between
"we have a candidate that looks good" and `strategy::StrategyRegistry`
actually running it for a slot (`scalp`, `snipe`, `copy`, `momentum`,
`mean_revert`, `curve_ride`, `perp_basis`, `maker_exit`) — automatically,
every time a challenger clears the bar, with rollback the moment it
stops clearing it.

## What it actually checks, in order

1. **[`gates::PromotionGate`]** — minimum walk-forward IC (no absolute
   value trick: a confidently *wrong* candidate never passes), minimum
   paper P&L, minimum trade count, maximum drawdown. Every threshold has
   a conservative default; the owner tightens or loosens them by
   constructing a different `PromotionGate`, never by editing this
   crate.
2. **[`champion::ChampionChallenger`]** — a challenger only takes a slot
   by beating the current champion's own walk-forward IC, never by
   matching it. An empty slot is won outright.
3. For a `types::Mode::Live` target only: **two-agent agreement**, reused
   from `agents_runtime` (the same mechanism every other large action in
   this workspace uses) and gated by `policy::VoteThresholds`'s existing
   `required_votes_for_live_post` — this crate does not invent a second
   threshold the owner would have to keep in sync with the first. Two
   independent agents each hash the same `(slot, alpha_id, strategy_id)`
   via [`live_promotion_intent_hash`] and land on the same vote without
   coordinating; one approving agent is never enough.

Only after all three pass does `promote` write a
[`Promotion`] and install a new [`champion::ChampionRecord`].

## Rollback

[`DefaultPromoter::rollback`] demotes a slot's current champion and
restores whichever one it displaced — never leaves the slot empty by
accident, never guesses a "next best" replacement on its own. Use
[`rollback::drawdown_breached`] to decide *when* to call it from a live
monitoring loop (outside this crate); `rollback` itself just does the
swap and the audit once asked.

## Audit trail

Every promotion and every rollback is one row in `storage`'s own
`reports` table — the same collection `storage`'s own doc comment
already earmarks for "a future `report`/`promote` crate", so this crate
never had to wait for `report` (FP-37, not yet built) to land first. A
rollback also closes out the demoted strategy's final attribution via
`strategy::record_pnl`, the same call `strategy::attribution` makes for
every other PnL snapshot.

## What this crate will never do

- Never reads, logs, or holds a real key — it does not depend on
  `keystore` or `signer` at all.
- Never clears the kill switch and never raises a `policy::Caps` cap —
  [`mcp::list_candidates`] and [`mcp::propose`] are read-only; actually
  moving a slot to `types::Mode::Live` still goes through
  [`DefaultPromoter::consider`], which independently re-checks the gate
  and the vote every single time, no matter what an agent's proposal
  says.
- Never broadcasts, posts, or launches anything on mainnet. This crate
  is pure decision-making over evidence it is handed; the actual send
  still goes through `lander`/`rpc` elsewhere, under the owner's policy
  and the kill switch.
