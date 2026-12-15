---
name: parabolic-holder
description: Check and collect what a Parabolic launch owes a holder. Use when the user holds a coin launched on Parabolic and asks whether the dev is legit, whether the dev dumped, what they are owed, how to claim, or wants to report a dev dump.
---

# Parabolic for holders

Every Parabolic launch locks the dev's creator fees and tokens on chain. If the dev exits early, ships nothing by their milestone deadline, or a dump report is confirmed, the dev's unvested fees go to holders. All tools come from the `parabolic` MCP server; reads need no wallet, claims sign with the local wallet.

## What do I hold, and what am I owed

1. `parabolic_holder_positions` (defaults to the local wallet): every Parabolic coin held, share of supply, whether the dev exited early, what holders of that coin were credited (`holder_pool_total`, lamports) and what this wallet already received.
2. For one coin, `parabolic_launch` with `wallet` shows the claimable amount once a holder snapshot root is active.
3. `parabolic_holder_claims` lists every launch where the wallet has a claim live right now, each proof checked against the on-chain root.
4. `parabolic_claim_holder_share` claims it. Anyone can also pay a holder without their signature with `parabolic_push_holder_share` (the caller pays the small receipt rent). Payouts are also pushed to holders automatically by the keeper, so "already received" may grow without a claim.

Show SOL, not lamports (1 SOL = 1,000,000,000 lamports). Link every number to its transaction.

## Is this dev legit

- `parabolic_check_claim` with the coin mint: locked verified launch, on the Parabolic curve but never locked, or not a Parabolic launch.
- `parabolic_dev_record` with the dev wallet: every launch they locked and how each ended, milestone plans, dump reports, chapter.
- `parabolic_launch_trades` with the mint: the dev's own trades are marked `by_dev`.
- `parabolic_launch_holders`: concentration; the dev's wallet is marked.

## What the trading terminals show

- `parabolic_market_check` with the mint (mainnet): the dev wallet, that dev's coin count (5+ = serial launcher), mint/freeze authority and every pool, as Jupiter and DexScreener report them (the data Axiom, Uxento and GMGN display), set against Parabolic's own record. A pool outside the launch's Meteora pool means fees there skip the dev pool.
- `parabolic_venue_links`: the coin's pages on Axiom, GMGN, BullX, Terminal, DexScreener, Jupiter and Solscan. Links marked `verified: false` use the venue's best-known format.

## Trading and cranks

- `parabolic_buy` / `parabolic_sell` trade on the launch's curve. Simulate first; sending needs a slippage floor (`min_tokens_out` / `min_lamports_out`).
- Anyone can run the public cranks: `parabolic_harvest_fees` moves Meteora creator fees into the dev pool, and `parabolic_expire_milestones` credits holders once a milestone deadline passes unmet.

## Reporting a dump

`parabolic_report_dump` files a report with evidence (a transaction or a sibling-wallet sell). It is reviewed; if confirmed and not vetoed within 24 h, the lock is forfeited, the reporter gets a bounty of up to 10% and the rest goes to holders. Only report what the evidence shows; a rejected report pays nothing. Simulate first, send only after the user says yes.

## Rules

- Never ask for or print a private key or seed phrase.
- Every write: call without `send` first, show the simulation, send only after a yes.
