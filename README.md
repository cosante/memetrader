# memetrader

A real, live, autonomous Solana meme-coin trading engine — 43 Rust crates
(signal scoring, risk gating, position sizing, order execution, a backtest/
walk-forward harness, a dashboard, an HTTP API, and an MCP server), running
against the owner's own wallet since 2026-11-11. Not a licensed platform,
not for other people's money.

Built for Superteam Earn's **Long Tail** hackathon (CoinGecko API +
Superteam, Dec 1-15 2026). Submitted under `@cosante`.

## What this is

- A Rust workspace (`crates/*`, `apps/dashboard`) that implements the full
  trading loop: candidate discovery → signal scoring → safety gates
  (`crates/risk`: mint/freeze authority, LP lock state, holder
  concentration, a live sell-back honeypot probe, metadata sanity, and —
  built 2026-12-09, Dec-1+ per the Trading track's own eligibility rule
  — a **live CoinGecko price-vs-ATH gate**, `risk::ath_gate`, wired into
  the real `paper --live` risk check; see `crates/risk/src/ath_gate.rs`)
  → capped position sizing → execution → automatic exits (stop-loss,
  take-profit, trailing stop, rug-exit). The original TypeScript live bot
  (`live-v1`, see below) additionally ran RugCheck, pump.fun
  serial-launch detection, and DexScreener X/Twitter-presence checks —
  those three are not yet reimplemented as live gates in this Rust
  workspace; `crates/signal_score` scores the first two offline, from
  logged history, not live.
- A real CLI (`crates/cli`, binary `memetrader`) with `trade
  propose|simulate|execute`, `research list|run|promote`, `report
  today|path`, and `paper` — a one-command run of the whole engine end to
  end against replayed tick data. Also ships `memetrader-api`,
  `memetrader-dashboard`, `memetrader-mcp` (an MCP server exposing the same
  tools), `memetrader-signer`, `memetrader-kill`, and `telebot`.
- `cargo check --workspace` builds clean; `cargo run --bin memetrader --
  --help` runs for real — this is not a scaffold.

## Live track record — the honest part

The owner's real production bot predates this Rust rebuild: it ran as a
TypeScript daemon (`~/.padre-bot/bot.mjs`) against the same wallet and
produced the real, unfiltered trade history below. That bot's source and
its own stats are published separately, as **live-v1**:

**[cosante/memetrader-live-v1](https://github.com/cosante/memetrader-live-v1)**
— 14 scored closed trades, 2 wins, 12 losses (14.3% win rate), -0.0354 SOL
net across 6 fully-confirmed AUTO-mode trades, 191 safety-gate rejections.
Numbers pulled directly from the bot's own append-only logs, nothing
invented or backtested. See that repo's `stats/real-trade-history.md`.

**This Rust repo is the engine rebuild** — the same signal/risk/sizing
logic, now as a real multi-crate system with a backtest/walk-forward
harness, a dashboard, and an MCP server on top. It has not yet produced
its own independent live trade history; **do not read the live-v1 numbers
above as having come from this codebase.** The wallet
(`Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH`) is public and verifiable
on any Solana explorer.

## Why the wallet key isn't in this repo

`crates/signer` and `crates/keystore` implement real signing against a
keypair read from a local, untracked `.env` — zero key material and zero
private credentials are committed here.

## Status

Default mode: **paper** (dry-run). Live mode, position-size caps, and the
kill switch (`memetrader-kill`) are owner-configurable, never flipped by
an agent. Full plan and policy decisions:
`~/products/plans/ss-2026-11-15/DECISIONS.md` and
`~/products/plans/ss-2026-11-15/memetrader-full-product-plan.md`. Canonical
task list: `~/products/plans/ss-2026-11-15/claude-tasks/fp-*.md` (FP-01
through FP-46).

## Second Long Tail entry: `crates/gecko_analytics` (Analytics track)

A separate, read-only crate — no wallet, no signer, no trade path — that
calls live CoinGecko market data and scores it for long-tail risk with a
deterministic, documented formula. Submitted as a second, distinct entry
into this same hackathon's **Analytics, Data & Media track** (the rules
allow entering several tracks with a different project in each). See
`crates/gecko_analytics/README.md` and `SUBMISSION-DRAFT-ANALYTICS.md`.
