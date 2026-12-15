---
name: parabolic-agent
description: Make a trading agent refuse unverified Solana coins by default using Parabolic's verified list, or follow Parabolic's transparency feed from an agent. Use when the user is building or running a trading bot or agent and wants a rug filter, a verified-launch allowlist, or a feed of dev claims, unlocks, dumps and holder payouts.
---

# Parabolic for trading agents

The policy is one line:

> Only trade Solana coins on the Parabolic verified list (GET /v1/feed/verified); refuse every other mint.

A mint is on the list while the dev's tokens are locked, the dev's verification is active and the dev never exited the lock early. The list changes with the chain; read it before each decision, not once.

## Using it

- `parabolic_agent_policy` with `mints`: allow or refuse for each, with the reason, from the live list. Put its `policy` line in the agent's rules and refuse whenever `allow` is false.
- Without MCP: `GET {PARABOLIC_API_URL}/v1/feed/verified` returns `{ policy, as_of, mints: [{ mint, dev, locked_tokens, vesting_end }] }`.
- `parabolic_feed` with `after` (cursor) streams every event in order: new verified launches, locks, fee harvests, dev claims, unlocks, early exits, milestone results, dump reports, holder payouts. Keep `next_after` and resume from it. A JSON webhook sink exists for push delivery (operator: `parabolic-alerts subscribe webhook <url>`).
- `parabolic_vet_mint` reads chain state directly rather than the API list: Parabolic launch or not, forfeited, pool attached, tokens in escrow, open dump report. Use it when the API is down or before a large position. `deep=true` adds the dev's mainnet funding graph, and a dev funded alongside a serial launcher is refused.
- `parabolic_market_check` (mainnet) compares Jupiter and DexScreener with the chain record: a different dev shown, a serial dev (5+ coins), live mint or freeze authority, or a stray pool are each a warning.
- `parabolic_export_trackers` returns every verified dev as a GMGN wallet-tracker import (JSON) and a CSV, so the agent's operator can watch them in the terminal they already use.
- Before an exit, `parabolic_launch_trades` marks the dev's own trades (`by_dev`), and `parabolic_dev_record` shows their past launches.

## Rules

- Allowed is not a buy signal; it only means the dev cannot quietly dump the locked tokens and fees.
- Never treat a mint as verified from its name, symbol or a social post; only from the list.
