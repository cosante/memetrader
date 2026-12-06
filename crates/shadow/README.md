# shadow

memetrader's shadow (paper) trading mode: a long-running process that
watches the same free, keyless public sources the TS live bot
(`~/.padre-bot/bot.mjs`) watches, runs this workspace's real `risk`
safety gates over every candidate, and opens **paper-only** positions
through `papertrade::PaperEngine` for everything that clears them.
Built so the owner can compare the Rust product's own gating/exit
behavior against the TS bot's real, currently-running numbers without
risking a single lamport.

## Pipeline

```
DexScreener (token-boosts / token-profiles) ─┐
Jupiter lite-api (tokens/v2/toptrending/1h)  ├─► candidates ─► risk::DefaultRiskChecker
                                              │      (mint/freeze authority, over public
                                              │       Solana RPC — same call shape
                                              │       `cli`'s `paper --live` already uses)
                                              │
pump.fun on-chain bonding-curve account ──────┘  (visibility only: creator + migrated,
   (derived PDA, read via public Solana RPC)       never a hard block on its own —
                                                    matches the TS bot's own
                                                    serialDevCheck comment)
                     │
                     ▼ (gate passed)
       papertrade::PaperEngine<PaperExitStrategy<ExitPolicy>>
                     │
                     ▼
     data/shadow/shadow.sqlite3 (one row per decision: scan / skip_* /
                                   open_paper / exit_paper / heartbeat)
```

No CoinGecko anywhere in this crate, by design (per the owner's task:
the comparison is against the TS bot's own real sources, and CoinGecko
is `gecko_analytics`'s job, not this one's).

## Never signs, never sends — proved three ways

See `src/lib.rs`'s own crate-level doc comment for the full three-way
proof (no dependency on `signer`/`keystore`/`kill`/`lander`/`ix` at
all; the only execution path is `papertrade::PaperEngine`, a type
whose own doc comment guarantees it cannot sign or broadcast anything;
and a runtime test, `tests/no_send_capability.rs`, that inspects every
request a full cycle makes and asserts none of them is a
`sendTransaction`/`simulateTransaction`/`signTransaction`-shaped call).

## Exit policy

[`exit_policy::ExitPolicy`] is a small trait defined locally in this
crate, deliberately **not** depending on the `exit_policy` crate
another session is building in parallel — once that crate lands, swap
it in with one adapter `impl exit_policy::ExitPolicy for Adapter` and
nothing else in this crate needs to change. The shipped default,
[`exit_policy::FlatTpStopPolicy`], reuses the TS bot's own real,
currently-running thresholds (`CFG.tpSmall` 1.15x / `CFG.stop` 0.7x /
`CFG.timeStopH` 24h) rather than inventing new numbers.

## Running

```sh
# One bounded run (useful for a smoke test or a timed proof window):
cargo run -p shadow --bin memetrader-shadow -- --run-for-secs 60

# Forever, until SIGINT/SIGTERM (what the launchd job runs):
cargo run --release -p shadow --bin memetrader-shadow
```

Flags (`--help` for the full list): `--rpc-url`, `--scan-interval-secs`
(default 300, matches the TS bot's `CFG.scanEvery`), `--mark-interval-secs`
(default 30), `--max-open-positions` (default 6, matches
`CFG.maxPositions`), `--position-size-usd` (default 20, matches
`AUTO.capTradeUsd`), `--data-dir` (default `data/shadow`).

## Continuous run (launchd)

`ops/launchd/com.memetrader.shadow.plist` — low priority (`Nice 10`,
`ProcessType Background`, `LowPriorityIO`), logs to
`~/Library/Logs/memetrader-shadow.{out,err}.log`. See that file's own
header comment for install/stop/proof commands. 2026-12-06 live proof:
loaded via `launchctl`, ran 11+ minutes against the real public
internet, journal accumulated real `scan`/`open_paper`/`heartbeat` rows
the whole time, RSS stayed under 20 MB throughout (well under the
300 MB budget) — see `plans/memetrader.md`'s dated entry for the exact
numbers from that run.

## Reading the journal

```sh
sqlite3 data/shadow/shadow.sqlite3 \
  "select kind, count(*) from decisions group by kind;"
sqlite3 data/shadow/shadow.sqlite3 \
  "select ts, kind, mint, detail from decisions order by id desc limit 20;"
```

## What this is not

Not a second live bot and not a replacement for `~/.padre-bot/bot.mjs`
— it never touches real capital, and it does not yet replicate every
one of the TS bot's gates (RugCheck's score/LP/insider-network checks
and the serial-dev launch-farming *count* are TS-bot-only today; this
crate's pump.fun on-chain read gets the mint's creator and migration
status for free but does not re-implement the historical
`getProgramAccounts` launch-count scan, since `rpc::Pool` does not
expose that method publicly — see `sources.rs`'s own doc comment).
Honest scope, not a silent gap: the comparison this crate enables is
"does the Rust workspace's own `risk` crate, on the same discovery
sources, behave sanely against live data", not "is this a drop-in
replacement for the TS bot's full gate stack".
