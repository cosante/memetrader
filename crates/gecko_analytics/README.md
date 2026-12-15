# gecko_analytics

Standalone long-tail market analytics on live CoinGecko Onchain DEX
data for Solana pools. Built for Superteam Earn's **Long Tail**
hackathon (CoinGecko API + Solana, 2026-12-01..15), **Analytics, Data
& Media track** — a second, deliberately separate entry from this
repo's own Trading-track submission (`SUBMISSION-DRAFT.md` at the repo
root). See `SUBMISSION-DRAFT-ANALYTICS.md` for the Analytics-track
submission text.

## Why this is a different project, not the Trading bot relabeled

- No wallet, no signer, no keystore, no kill switch, no trade path —
  `Cargo.toml` names zero dependency on `signer`/`keystore`/`kill`/
  `lander`/`rpc`/`ix`/`venues`, enforced by `tests/no_wallet_deps.rs`
  (reads the manifest itself, not a comment).
- Different data source and use: it calls **CoinGecko's Onchain DEX
  API** live (`GET /onchain/networks/{network}/trending_pools`) to
  score market-wide pool risk. The Trading entry uses CoinGecko only
  for one per-mint safety gate (`risk::ath_gate`, coin-by-contract
  endpoint) inside its trade decision.
- Different output: a standalone markdown + JSON *research report* on
  market-wide pool risk, not a trade decision or P&L statement.
- Its own binary (`longtail_analytics`), its own README, its own
  submission draft.

## How Coingecko API is used

CoinGecko is the only data source. With `COINGECKO_API_KEY` set it calls
`GET /onchain/networks/solana/trending_pools`; without a key it falls back
to the keyless `GET /coins/markets` (category `solana-meme-coins`). Every
report carries the line "Data by CoinGecko API".

## How Solana is used

It scores Solana onchain market data: Solana DEX pools (`network=solana`)
or the Solana meme-coin category in the keyless fallback.

## Run it for real

```sh
cargo run -p gecko_analytics --bin longtail_analytics
# or against a specific page:
cargo run -p gecko_analytics --bin longtail_analytics -- --network solana --page 2
```

No API key needed — it calls CoinGecko's public tier by default. If
`COINGECKO_API_KEY` is set (the free Analyst plan every registered
Long Tail builder can claim, normally $129/mo — see the hackathon's
own Builder Kit), it is sent automatically as `x-cg-pro-api-key` for
higher rate limits.

Writes `data/gecko-analytics/{network}-trending-pools.md` and
`.json`.

## The score, in full

`score.rs`'s doc comment is the actual spec: four signals
(illiquidity, momentum reversal, hourly turnover, buyer/seller
imbalance), each normalized to `[0.0, 1.0]`, composited as an
unweighted mean of whichever signals the live data actually contains.
No LLM, no learned weight — same transparent-threshold house style as
`signals::score`/`alpha` elsewhere in this workspace.

## Tests

`tests/parses_real_fixture.rs` runs against
`testdata/trending_pools_solana.json` — the exact bytes CoinGecko
returned on 2026-12-06 for `GET
/onchain/networks/solana/trending_pools?page=1`, not a hand-written
fixture. `cargo test -p gecko_analytics` never makes a network call;
only the `longtail_analytics` binary does.
