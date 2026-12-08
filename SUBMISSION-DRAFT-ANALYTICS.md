# Superteam Earn submission draft — Long Tail, Analytics track (paste-ready)

Second, deliberately separate entry alongside this repo's Trading-track
submission (`SUBMISSION-DRAFT.md`). Per the hackathon's own FAQ ("Can I
enter more than one track? Yes, with a different project in each. You can
win once per track."), this is a distinct deliverable: a read-only
analytics crate with its own README, its own binary, and zero dependency
on the Trading entry's wallet/signer/execution path (enforced by
`crates/gecko_analytics/tests/no_wallet_deps.rs`, which reads the crate's
own `Cargo.toml`, not just a comment).

## Project name

memetrader — long-tail analytics (`gecko_analytics`)

## One-line description

A standalone Rust crate that scores live CoinGecko market data for
long-tail risk — illiquidity, momentum reversal, turnover, and buyer/seller
imbalance on Onchain DEX pools (or a keyless market-cap/volatility/drawdown
fallback) — with a fully documented, deterministic formula, no LLM.

## Track: Analytics, Data & Media

## What role does CoinGecko API play in your project?

It is the only data source. `gecko_analytics::client::GeckoClient` calls
CoinGecko's Onchain DEX API (`GET /onchain/networks/{network}/trending_pools`)
when `COINGECKO_API_KEY` is set (the free Demo/Analyst plan every
registered Long Tail builder can claim), and falls back automatically to
the genuinely keyless `GET /coins/markets` endpoint otherwise — verified
live on 2026-12-06 that the Onchain DEX endpoints 401 without a key despite
CoinGecko's own "Keyless Public API" docs listing them as keyless; see
`crates/gecko_analytics/src/client.rs`'s doc comment for the exact finding.
Every number in the report comes straight from that live response —
nothing is invented or backtested.

## How does your project use Solana?

It scores Solana-network pools from CoinGecko's Onchain DEX API
(`network=solana`) by default, and the keyless fallback filters to the
`solana-meme-coins` category — both paths are Solana-specific long-tail
market data, not a generic multi-chain report.

## What's real vs. what's simulated (stated for the judges, not buried)

- **Real, verified 2026-12-06**: `cargo check -p gecko_analytics` and
  `cargo clippy -p gecko_analytics -- -D warnings` both build clean;
  `cargo test -p gecko_analytics` passes 24/24 tests, including three
  integration tests against real saved CoinGecko response bytes
  (`testdata/trending_pools_solana.json`,
  `testdata/coins_markets_solana_meme_asc.json` — not hand-written
  fixtures). `cargo run -p gecko_analytics --bin longtail_analytics` was
  run live against the real CoinGecko API with no key and produced a real
  report: 100 real Solana meme coins scored, top composite risk 0.621
  (`titcoin`), written to `data/gecko-analytics/solana-meme-coins-coins-markets.{md,json}`.
- **`COINGECKO_API_KEY` is now set** (updated 2026-12-09, re-verified live
  this same session): `cargo run -p gecko_analytics --bin
  longtail_analytics` with the key exported now hits the richer **Onchain
  DEX trending-pools path** for real — `20 pools scored, top composite
  risk: 0.410 (BP / USDC)`, written to
  `data/gecko-analytics/solana-trending-pools.{md,json}`. This resolves
  the "keyless fallback only" gap this section used to flag; no code
  change was needed, same binary, same crate.
- **Demo video recorded 2026-12-06** (see below) — the submission form's
  remaining required field is filled. It still shows the keyless
  `/coins/markets` path (recorded before the key was set); still an
  accurate, real demo, and not required to be re-recorded to submit.

## Team members' X handles

@cosante

## Repository

https://github.com/cosante/memetrader (crate: `crates/gecko_analytics`)

## Demo video

80s, 1920x1080, silent (no voiceover), code-rendered from a real live
`cargo run -p gecko_analytics --bin longtail_analytics` run (keyless
`/coins/markets` fallback) and its real 100-coin scored report:
https://github.com/cosante/memetrader/blob/main/docs/demo/memetrader-analytics-demo.mp4

## Any feedback on building with CoinGecko API?

CoinGecko's own "Keyless Public API" docs (`docs.coingecko.com/docs/keyless-public-api`)
list 20 onchain DEX endpoints as not requiring sign-up, but a live,
UA-varied check against `api.coingecko.com/api/v3/onchain/...` on
2026-12-06 found every onchain call returning `401 Requests without API
key are not allowed for this endpoint`. The plain `/coins/markets`
endpoint is genuinely keyless. Worth a docs fix so builders don't lose
time chasing a 401 they weren't expecting.
