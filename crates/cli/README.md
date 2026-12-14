# cli

CLI twin of the MCP tools for Claude Code shells and owner inspect
commands — same contract as `mcp_server`, preferred when MCP is down.
Every subcommand calls directly into the exact same `mcp_server::tools::*`
function the stdio transport would.

## The one-command paper run

```
cargo run -p cli -- paper
```

Runs the whole engine end to end in paper mode against a bundled,
recorded tick fixture (`crates/evalkit/testdata/ticks_pump_dump.jsonl`,
an 80-tick synthetic pump-and-dump, real BONK mint address):

1. Loads the fixture (`evalkit::load_ticks_file`).
2. Replays two real strategies (`evalkit::BuyAndHold`,
   `evalkit::MomentumThreshold`) through `evalkit::run_backtest`, which
   itself replays through `papertrade`'s own fill-simulation engine —
   the same accounting a live run would produce, never a second
   parallel model.
3. Ranks them (`evalkit::build_leaderboard`), writes
   `leaderboard.json`.
4. Books the winning strategy's net P&L into the real monetization
   ledger (`monetization::trading::record_fill`).
5. Builds and writes a real daily report
   (`report::DefaultReporter`) — both the owner-facing markdown and
   the agent-facing JSON.
6. Proposes (never sends) an educational Cosante draft summarizing the
   run (`social::DefaultPoster`) — the independence linter runs for
   real; nothing posts.

Zero network, zero keys, zero real trades anywhere in this path.
Verified output (2026-11-18, `/tmp` scratch run, not checked into the
repo): `momentum_threshold` ranked #1 at **+$431.94 (+43.19%)**,
`buy_and_hold` #2 at **-$493.10 (-49.31%)** — the exact same real
numbers a prior session's manual `evalkit-cli` run against the same
fixture produced, confirming this command drives the real engine, not
a re-implementation of it.

This subcommand is not part of FP-36's own named subcommand list
(`trade`/`research`/`report`) — added for this session's own explicit
ask ("one command runs the whole engine end to end in paper mode").

## The one-command **live** paper run

```
cargo run -p cli -- paper --live
```

Same end-to-end pipeline as above, except step 1 ingests **real public
market data over a real window of wall-clock time** instead of
replaying a file:

1. Polls `papertrade::JupiterPriceFeed` (`https://api.jup.ag/price/v3`,
   a plain keyless GET — free, no signup, no paid endpoint) for a real
   mint (`--mint`, defaults to wrapped SOL — deep liquidity means the
   quoted price actually moves within a short window, unlike many
   lower-volume meme mints whose quote barely changes between polls a
   few seconds apart) every `--interval-secs` (default 15s) for
   `--ticks` real polls (default 16, ≈4 minutes total).
2. Feeds every real tick to `papertrade::SimpleLiveMomentum` (shared
   with `papertrade`'s own `live_smoke` example) through the same
   `papertrade::PaperEngine` fill-simulation/cost-model code the fixture
   path and every backtest in this workspace share — real paper fills,
   not a second parallel accounting model.
3. Books the real net P&L from the window into the real monetization
   ledger (`monetization::trading::record_fill`).
4. Builds and writes a real daily report (`report::DefaultReporter`).
5. Proposes (never sends) an educational Cosante draft summarizing the
   real run (`social::DefaultPoster`).

Zero network call anywhere outside the one public price GET; zero
keys; zero real trades; nothing here signs or sends a transaction.

Verified output (2026-11-18, real run against live `api.jup.ag`,
wrapped SOL mint, defaults — 16 ticks / 15s interval / ≈4 minutes,
`/tmp` scratch DB, deleted after): **16/16 real ticks processed, 0
feed errors, 7 real fills**, net PnL **-$13.669759** (fees $11.86 +
tips $0.14 ate a small realized gain plus a small unrealized loss —
the honest, not-optimistic result the conservative cost model is
built to produce for a naive momentum strategy chasing every tick of a
liquid, low-volatility asset like SOL), booked as a real
`TradingPnl` ledger entry and written to a real `2026-11-18-pnl.{md,json}`
report (both files showed the exact same `-13.669759` line). See the
dated entry in `plans/memetrader.md` for the full output.

Flags: `--mint`, `--ticks`, `--interval-secs`, `--out-dir`,
`--starting-cash-usd` (see `--help`).

## Other subcommands

- `trade propose|simulate|execute` — sizes a trade against the owner's
  caps, reports that this build has no live simulator wired in, and
  books a paper fill. `execute` refuses anything but `Mode::Paper`.
- `research list|run|promote` — lists published alpha candidates,
  runs a demo experiment and publishes it, or considers (never
  silently promotes) a champion/challenger decision.
- `report today|path` — builds and writes today's daily report, or
  just prints where it would land.

Every mutating subcommand's own `--dry-run` flag defaults to `true`
(see `tests/help.rs`) — though in this build every mutating action is
already structurally paper-only regardless of that flag's value.

## Output

JSON to stdout by default; `--human` prints a short summary instead.
No secret ever reaches either rendering — this crate (and everything
it calls into) does not depend on `keystore`/`signer` at all.

## Deviations from FP-36's own spec

Workspace dependencies beyond FP-36's named list
(`types`/`logredact`/`mcp_server`/`agents_runtime`/`kill`): `storage`,
`policy`, `positions`, `portfolio`, `monetization`, `social`, `report`,
`papertrade`, `evalkit`, `alpha`, `walkfwd`, `promote` — needed
directly by the `paper`/`report`/`research` subcommands' own real
logic, not routed through `mcp_server` alone.

## Weekly safety re-check

```
cargo run -p cli -- --human audit --bot-dir ~/.padre-bot --sol-usd 130
```

Read-only. Checks the kill switch, the `AUTO`/`KILL` markers, open positions
and daily loss against the policy caps, AUTO buys per UTC day, and that the
`SKIP-*` gates are still rejecting candidates. Writes
`data/audits/<date>-safety-audit.{md,json}` and exits 2 on a violation. See
`crates/safety_audit/README.md`.
