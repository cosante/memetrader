# Superteam Earn submission draft — Long Tail (paste-ready)

## Project name

memetrader

## One-line description

A real, autonomous Solana meme-coin trading engine — 43 Rust crates for
signal scoring, risk gating, sizing, execution, backtesting and an MCP
server — built on top of the owner's live wallet, with an honest, real
trade-history record published alongside it.

## Track: Trading (primary)

**Why Trading, and not AI Agents:** memetrader is a deterministic,
rule-based trading system — RugCheck/CoinGecko-Onchain-DEX-and-Pools/
pump.fun/DexScreener signals combine through documented thresholds and a
transparent scoring formula, then a capped, fail-closed execution loop
buys and sells real SOL. There is no LLM and no learned policy in the
decision path.

## What's real vs. what's simulated (stated for the judges, not buried)

- **Real, verified**: `cargo check --workspace` builds the full 43-crate
  workspace clean; `cargo run --bin memetrader -- --help` runs for real
  and exposes `trade`, `research`, `report`, and `paper` subcommands. The
  wallet (`Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH`) is public and
  live on Solana mainnet.
- **The real trade history** (14 scored closed trades, 2 wins, 12 losses,
  14.3% win rate, -0.0354 SOL net) came from the owner's earlier
  TypeScript production bot against this same wallet, published
  separately as
  [cosante/memetrader-live-v1](https://github.com/cosante/memetrader-live-v1).
  This Rust repo is the engine rebuild of that same signal/risk logic; it
  has not yet produced its own independent live trades, and this
  submission does not claim otherwise.
- **No backtest is presented as a live result anywhere in this
  submission.**

## Team members' X handles

@cosante

## Repository

https://github.com/cosante/memetrader

## Live-proof repository (the bot that produced the real trade history)

https://github.com/cosante/memetrader-live-v1

## Demo video

132s, 1920x1080, silent (no voiceover), code-rendered from real captured
CLI/test/journal output — `memetrader --help`/`trade propose`/`paper`,
the exit-policy replay leaderboard, the live `memetrader-shadow`
decisions journal, the `simulate` crate's real test suite, and honest
live-v1 context:
https://github.com/cosante/memetrader/blob/main/docs/demo/memetrader-trading-demo.mp4
