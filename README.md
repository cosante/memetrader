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

Parabolic (repository name `memetrader`) is a Rust workspace that runs the full loop for Solana long-tail tokens: find candidates, score them, reject the unsafe ones, size a capped position, simulate the trade, execute, and exit on rules. It runs in **paper mode by default**. Live mode, size caps and the kill switch are set by the operator, never by an agent.

**Domain:** `parabolic.trade` (first choice) or `parabolic.build` will be acquired if Parabolic wins the Long Tail hackathon. Neither is registered by us today, so nothing in this repository points to them.

Built for Superteam Earn's **Long Tail** hackathon (CoinGecko API x Solana, 1 to 15 December 2026). Two entries come from this repository:

| Track | What | Where |
|---|---|---|
| Trading | The engine, with a CoinGecko price-vs-ATH safety gate in its risk path | this README |
| Analytics, Data & Media | A read-only long-tail risk report built only on CoinGecko data, with no wallet or trade path | [`crates/gecko_analytics`](crates/gecko_analytics) |

## Parabolic: launch and trade from your AI assistant (built 12-15 December)

The engine below is the trading half. The other half, built in the last days of the hackathon, is a
new way to launch and trade Solana coins without a terminal: you ask Claude, ChatGPT, Codex or Claude
Code, and one MCP server builds the transaction. Your own wallet signs it. Nothing is custodied.

- **One MCP server, 48 tools, two transports.** `crates/parabolic_mcp`: stdio for Claude Code
  (`apps/parabolic`, installable as a plugin with skills), Streamable HTTP (MCP spec 2025-06-18) for
  Claude custom connectors and ChatGPT Apps SDK cards (`apps/parabolic/chatgpt`), and a Codex config
  (`apps/parabolic/codex`). Every transaction is simulated first and sent only after the user says yes.
- **CoinGecko market data in every trade decision.** `parabolic_coingecko_market` reads CoinGecko's
  Onchain DEX API for any Solana mint: USD price, FDV, market cap, 24h volume, total liquidity and its
  deepest pools with last-hour buyers vs sellers. The same block is attached to the verified-only trade
  filter (`parabolic_agent_policy`, which with `min_liquidity_usd` also refuses verified coins too thin
  to trade), to the deep vet (`parabolic_vet_mint`, as cautions for thin liquidity, wash-like churn and
  sell pressure) and to per-launch stats. The chain says whether the dev can dump; CoinGecko says
  whether there is a market to trade into. Without a key it falls back to the keyless contract lookup.
- **Verified developers, from real data only.** `crates/verified` scores a builder from Superteam Earn
  wins, GitHub ownership and on-chain launch history; nothing is self-reported. A funding-graph check
  links fresh wallets back to serial launchers.
- **A dev pool per verified coin** (`programs/dev-pool`, Anchor, deployed on devnet). Creator fees
  from Meteora DBC are harvested into the pool and vest against volume, holders and milestones. If the
  dev dumps, the unvested share goes to holders through a Merkle snapshot with per-holder claim receipts.
  Verified devs earn from volume over time instead of from selling supply.
- **Launch on Meteora DBC or pump.fun** (`crates/devpool_client`, `apps/launch`, a fork of Meteora
  Invent with an on-chain verified-dev gate). Known gap: a pump.fun launch with a first buy fails inside
  pump.fun's own `Buy` instruction on devnet; create-without-buy works.
- **Superteam chapter pools.** A chapter's treasury receives a share of its members' launch fees
  (`register_treasury`, proven on devnet with a real lock and harvest), plus chapter leaderboards.
- **Rescue for holders of rugged coins.** For a coin that rugged anywhere (not only on Parabolic):
  RugCheck plus funding-graph verdict, a holder snapshot from real balances, and a relaunch with a
  locked supply and a capped holder airdrop that refuses wallets linked to the rugger.
- **Shows up where traders already look.** `crates/parabolic_venues` builds the real links for
  Jupiter, DexScreener, pump.fun, Axiom, GMGN, BullX and Photon, with Jupiter and DexScreener market
  cross-checks.

Status: devnet for everything that signs; mainnet is read-only. LiteSVM tests run the program against
the real deployed Meteora DBC and pump.fun program bytes. Plan and dated done log:
`docs/PLAN-parabolic-platform.md`; product docs: `docs/product/`.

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

**Trading entry, Parabolic side.** `gecko_analytics::fetch_token_market` ([`crates/gecko_analytics/src/token_market.rs`](crates/gecko_analytics/src/token_market.rs)) calls `GET /onchain/networks/solana/tokens/{mint}` and `GET /onchain/networks/solana/tokens/{mint}/pools`, and without a key falls back to `GET /coins/solana/contract/{mint}`. Parabolic's MCP tools use it in `parabolic_coingecko_market`, in the verified-only trade filter `parabolic_agent_policy` (refuses verified coins under a liquidity floor), in `parabolic_vet_mint` and in `parabolic_stats`. Checked live on 15 December through the MCP server against BONK: price, $1.25M liquidity across 5 pools (Orca, Meteora, ZeroFi, Raydium CLMM), and a sell-pressure caution from last-hour buyers vs sellers; an unindexed mint returns `indexed: false` instead of an error.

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
