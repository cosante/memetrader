<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/parabolic-wordmark-dark.svg">
    <img src="docs/brand/parabolic-wordmark.svg" alt="Parabolic" width="420">
  </picture>
</p>

<p align="center">
  <strong>An autonomous Solana long-tail trading engine, written in Rust.</strong><br>
  Signal scoring, live safety gates, capped sizing, simulated-first execution, backtesting, and an MCP server for coding agents.
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-0B0D10?logo=rust&logoColor=white">
  <img alt="Solana" src="https://img.shields.io/badge/Solana-mainnet-0B0D10?logo=solana&logoColor=white">
  <img alt="CoinGecko API" src="https://img.shields.io/badge/data-CoinGecko%20API-22C55E">
  <img alt="Default mode" src="https://img.shields.io/badge/default-paper%20mode-22C55E">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#how-coingecko-api-is-used">CoinGecko API</a> ·
  <a href="#how-solana-is-used">Solana</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#live-track-record">Track record</a> ·
  <a href="crates/gecko_analytics">Analytics entry</a>
</p>

---

Parabolic (repository name `memetrader`) is a Rust workspace of 49 crates that runs the full loop for Solana long-tail tokens: find candidates, score them, reject the unsafe ones, size a capped position, simulate the trade, execute, and exit on rules. It runs in **paper mode by default**. Live mode, size caps and the kill switch are set by the operator, never by an agent.

**Domain:** `parabolic.trade` (first choice) or `parabolic.build` will be acquired if Parabolic wins the Long Tail hackathon. Neither is registered by us today, so nothing in this repository points to them.

Built for Superteam Earn's **Long Tail** hackathon (CoinGecko API x Solana, 1 to 15 December 2026). Two entries come from this repository:

| Track | What | Where |
|---|---|---|
| Trading | The engine, with a CoinGecko price-vs-ATH safety gate in its risk path | this README |
| Analytics, Data & Media | A read-only long-tail risk report built only on CoinGecko data, with no wallet or trade path | [`crates/gecko_analytics`](crates/gecko_analytics) |

## Screenshots

| | |
|---|---|
| ![CLI](docs/screenshots/01-cli.png) | ![Trade proposal in paper mode](docs/screenshots/02-trade-propose.png) |
| The `memetrader` CLI: trade, research, report, paper | A trade proposal checked against risk caps; paper mode never sends |
| ![Strategy leaderboard](docs/screenshots/03-strategy-leaderboard.png) | ![Long-tail risk report](docs/screenshots/05-longtail-risk-report.png) |
| Exit-policy replay leaderboard on recorded Solana ticks | Analytics entry: 100 Solana meme coins scored from live CoinGecko data |

Shadow mode paper-trading live candidates, zero wallet risk: [`docs/screenshots/04-shadow-paper-decisions.png`](docs/screenshots/04-shadow-paper-decisions.png).

## Demo videos

- Trading track, 2 min 12 s: [`docs/demo/memetrader-trading-demo.mp4`](docs/demo/memetrader-trading-demo.mp4)
- Analytics track, 1 min 20 s: [`docs/demo/memetrader-analytics-demo.mp4`](docs/demo/memetrader-analytics-demo.mp4)

## Quick start

Prerequisites:

- Rust stable (via [rustup](https://rustup.rs))
- `protoc`: `brew install protobuf` (macOS) or `apt-get install protobuf-compiler` (Debian/Ubuntu)

```sh
git clone https://github.com/cosante/memetrader.git
cd memetrader
cp .env.example .env            # COINGECKO_API_KEY is optional

cargo build --bin memetrader
cargo run --bin memetrader -- --help

# Analytics entry: runs with no API key, using the keyless /coins/markets endpoint
cargo run -p gecko_analytics --bin longtail_analytics

# Tests the judges can run without any key
cargo test -p risk -p gecko_analytics -p launch
```

`.env.example` holds two values: `COINGECKO_API_KEY` (optional; unlocks the Onchain DEX endpoints) and `RPC_URL_PRIMARY` (defaults to the public Solana mainnet RPC).

## How Coingecko API is used

**Trading entry.** `risk::ath_gate` ([`crates/risk/src/ath_gate.rs`](crates/risk/src/ath_gate.rs)) calls `GET /coins/{platform}/contract/{contract_address}` with `platform=solana`, looked up directly by the candidate's mint address, and flags any mint trading at 20% or less of its own all-time-high USD price. It is switched on in the `memetrader paper --live` risk path. Checked live on 9 December against BONK and dogwifhat: both resolved and were flagged at 3.24% and 2.48% of ATH.

**Analytics entry.** CoinGecko is the only data source. With a key it calls `GET /onchain/networks/solana/trending_pools`; without one it falls back to the keyless `GET /coins/markets` for the `solana-meme-coins` category, so it runs with no setup.

Every report that shows CoinGecko data carries the line **"Data by CoinGecko API"**.

## How Solana is used

- Decodes Solana program logs and accounts for pump.fun, PumpSwap, Raydium AmmV4/CPMM, Meteora DAMM and Jupiter, against published IDLs.
- Reads account state over RPC and runs a sell-back honeypot probe with `simulateTransaction` before any send.
- Detects serial pump.fun launches with `getProgramAccounts` and `getSignaturesForAddress`.
- Trades from a public mainnet wallet: `Hg5wCc2RCuYNS21inM7zyqk89buyms4b76wTNcqGw1mH`.
- The CoinGecko gate takes Solana mint addresses directly as its lookup key.

## Architecture

```
candidates ──▶ signal score ──▶ risk gates ──▶ sizing ──▶ simulate ──▶ execute ──▶ exit policy
 (ingest,        (signal_score,   (risk: ATH,     (sizing,     (simulate:   (executor:    (exit_policy:
  shadow)         alpha)           RugCheck,       portfolio)   slippage,    paper or      TP / stop /
                                   serial launch,               fees,        live)         trailing)
                                   socials, LP,                 honeypot)
                                   authorities)
```

| Area | Crates |
|---|---|
| Safety | `risk` (gates incl. CoinGecko ATH, RugCheck, serial-launch, socials), `simulate`, `kill`, `policy` |
| Decisions | `signal_score`, `alpha`, `strategy`, `sizing`, `portfolio`, `exit_policy` |
| Execution | `executor` (paper and live backends with identical order intents), `lander`, `signer`, `keystore`, `ix`, `venues` |
| Solana data | `decode`, `rpc`, `ingest`, `shadow` |
| Research | `backtest`, `walkfwd`, `papertrade`, `evalkit`, `report` |
| Interfaces | `cli` (`memetrader`), `mcp_server` (tools for Claude Code and other agents), `api` (HTTP twin of the MCP tools), `apps/dashboard` |
| Analytics entry | `gecko_analytics` (no wallet dependency, enforced by `tests/no_wallet_deps.rs`) |

The live backend refuses to sign or send unless an operator-created `~/.memetrader/LIVE` file exists, re-checked on every order.

## Built during the hackathon (from 1 December 2026)

- Four live risk gates wired into `paper --live` on 9 December: `risk::ath_gate` (CoinGecko), `risk::rugcheck_gate`, `risk::serial_launch_gate`, `risk::socials_gate`.
- `rpc::ProgramAccountFetcher` for `getProgramAccounts` and `getSignaturesForAddress`.
- `crates/gecko_analytics`, the Analytics-track entry (6 to 9 December).
- A clean-clone build fix, `.env.example`, and CoinGecko attribution in every report (15 December).

## Live track record

The real trade history comes from the earlier TypeScript bot that ran on the same public wallet, published separately at **[cosante/memetrader-live-v1](https://github.com/cosante/memetrader-live-v1)**: 14 scored closed trades, 2 wins and 12 losses (14.3% win rate), -0.0354 SOL net across 6 fully confirmed trades, and 191 safety-gate rejections, taken from the bot's own append-only logs.

This Rust engine is the rebuild of that bot. It has **not** produced its own live trade history yet, and none of the numbers above should be read as coming from this codebase. No backtest is presented as a live result.

## Keys and safety

- No key material is committed. `crates/signer` and `crates/keystore` read a keypair from a local, untracked `.env`.
- Paper mode is the default. Every send is simulated first (honeypot probe, slippage tolerance, itemized fees).
- Shadow mode and the analytics crate have no dependency on signing crates at all, enforced by tests that read their own manifests.

## Attribution

Market data: **Data by CoinGecko API** ([coingecko.com/en/api](https://www.coingecko.com/en/api)).

## License

Not yet released under an open-source license; all rights reserved.
