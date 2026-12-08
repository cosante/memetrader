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
rule-based trading system — on-chain risk checks plus a **live CoinGecko
price-vs-ATH gate** (built 2026-12-09, after the hackathon's 2026-12-01
start date — see below) combine through documented thresholds and a
transparent scoring formula, then a capped, fail-closed execution loop
buys and sells real SOL. There is no LLM and no learned policy in the
decision path.

## What role does CoinGecko API play in your project?

It is a core part of this track's own `crates/risk` safety-gate crate,
not just a separate analytics side project. `risk::ath_gate` (new
2026-12-09, `crates/risk/src/ath_gate.rs`) calls CoinGecko's real
`GET /coins/{platform}/contract/{contract_address}` endpoint — looked up
directly by a candidate's own Solana mint address, no CoinGecko coin id
needed — and flags any mint whose live USD price has fallen to 20% or
less of its own all-time-high USD price (`RiskFlag::FarBelowAth`): the
classic "buying someone else's dump" entry this gate exists to catch.
It is wired into `DefaultRiskChecker` (opt-in via
`with_gecko_ath_gate_from_env`) and turned **on** for the real
`memetrader paper --live` risk-gate path (`crates/cli/src/cmds/paper/live.rs`),
alongside this crate's existing on-chain mint/freeze-authority checks —
so CoinGecko market data now genuinely feeds the strategy's own trading
decision, not only a separate report. Reuses
`gecko_analytics::GeckoClient` (this hackathon's own Analytics-track
entry's HTTP client) rather than a second hand-rolled one.

**Run live for real, 2026-12-09**: `cargo run -p risk --bin
ath-gate-check` against two real, CoinGecko-listed Solana meme-coin
mints (BONK, dogwifhat) with `COINGECKO_API_KEY` set — both resolved and
both correctly flagged far below their own all-time highs (BONK 3.24% of
ATH, dogwifhat 2.48% of ATH), proving the gate against the live API, not
a fixture. `cargo test -p risk` (38/38) and `cargo test -p gecko_analytics`
(20/20) both pass; `cargo clippy --workspace -- -D warnings` and
`cargo check --workspace` are both clean with this change in.

## How does your project use Solana?

Every signal, gate, and simulated trade in this workspace is Solana-
specific: `crates/decode`/`crates/ingest` decode real Solana program
logs (pump.fun, PumpSwap, Raydium AmmV4/Cpmm, Meteora DAMM); `crates/rpc`
reads real Solana account state; `crates/risk`'s honeypot probe runs a
real Solana `simulateTransaction`; and the live wallet the engine trades
from, `Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH`, is a real Solana
mainnet address. The new `risk::ath_gate` gate takes that same workspace's
Solana mint addresses directly as its CoinGecko lookup key
(`platform="solana"`), so the CoinGecko integration is Solana-native, not
a generic multi-chain bolt-on.

## Any feedback on building with CoinGecko API?

The coin-by-contract-address endpoint
(`/coins/{platform}/contract/{contract_address}`) is the one genuinely
useful "I only have a mint address, not a CoinGecko coin id" lookup for a
Solana trading bot, and it worked cleanly and keylessly for both tokens
tested live (BONK, dogwifhat) — no complaint there. The one real
friction, already flagged in the Analytics-track entry's own feedback:
CoinGecko's "Keyless Public API" docs list the Onchain DEX endpoints
(`/onchain/...`) as not requiring a key, but a live, repeated check found
every onchain call 401ing without one — worth a docs fix.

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
