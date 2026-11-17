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
