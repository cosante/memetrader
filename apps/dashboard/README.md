# dashboard

Local, read-mostly dashboard so the owner can glance at P&L, open
positions, strategy attribution/promotion state, the alpha research
pipeline, the monetization ledger, a redacted audit tail, and the
public policy view — without a terminal.

**This is not the operator interface.** Agents drive this workspace
through `mcp_server` (stdio JSON-RPC) or `api` (its HTTP twin), both
documented elsewhere. This crate exists purely for a human glance; no
agent/MCP tool should ever point at it.

**No mutate route is registered anywhere in this crate.** Every page
handler only ever calls a `GET` route on a running `memetrader-api`
(itself read-only for every endpoint this crate calls — see
`crates/api/src/routes.rs`) or reads the on-disk kill-switch file
directly. `tests/read_only.rs` enforces this structurally: every
mutating HTTP method on every known path comes back `405`, and a list
of mutate-shaped path names (`/unkill`, `/caps/raise`, `/export_key`,
...) is confirmed to not exist at all.

See `plans/ss-2026-11-15/claude-tasks/fp-40-apps-dashboard.md` and
`plans/ss-2026-11-15/file-tree/tree-apps-dashboard.md` for the full
spec this crate implements.

## Running it

1. Start `memetrader-api` (binds `127.0.0.1:8089` by default; see
   `crates/api/README.md`). Note the local token it prints on first
   run, or set `MEMETRADER_API_TOKEN` yourself.
2. Start this binary with the same token:

   ```sh
   MEMETRADER_API_TOKEN=<token> cargo run -p dashboard --bin memetrader-dashboard
   ```

3. Open `http://127.0.0.1:8090/` (default; see env vars below).

## Env vars

| Var | Default | Purpose |
|---|---|---|
| `MEMETRADER_DASHBOARD_API_BASE` | `http://127.0.0.1:8089` | Where `memetrader-api` is listening. |
| `MEMETRADER_API_TOKEN` | *(none)* | Bearer token, shared with `memetrader-api` itself — this crate never mints its own. |
| `MEMETRADER_DASHBOARD_BIND` | *(unset)* | Override the full bind address. |
| `MEMETRADER_DASHBOARD_PORT` | `8090` | Port on `127.0.0.1` when `MEMETRADER_DASHBOARD_BIND` is unset. |
| `MEMETRADER_DASHBOARD_ALLOW_REMOTE` | `0` | Must be exactly `1` to accept a non-loopback peer, even if `MEMETRADER_DASHBOARD_BIND` was set to one. |

## Pages

| Path | Shows |
|---|---|
| `/` | Overview — equity, exposure, drawdown, a P&L sparkline. |
| `/positions` | Open positions and last marks. |
| `/strategies` | Per-strategy attribution plus every promotion/rollback decision. |
| `/alpha` | Published alpha research candidates (every row already cleared its publish-time IC gate). |
| `/ledger` | Every monetization line's expected/booked totals, including lines currently off. |
| `/audit` | A redacted tail of every report row, newest first. |
| `/policy` | The public (secret-free) policy view — read-only; edit `POLICY.toml`/`POLICY.md` directly to change anything shown here. |

The kill-switch banner (read straight off disk, independent of
whether `memetrader-api` itself is reachable) renders above the nav on
every page the instant the switch is tripped.

## One documented addition to `api`

This crate's `/strategies` page needed per-strategy attribution plus
promotion/rollback history, which `report::strategies::build_strategies_section`
already computes but which `api` (FP-35) had no route for yet (FP-35
predates FP-40). This crate's work therefore also added one new,
read-only `GET /v1/tools/get_strategies` route to `crates/api` — see
that crate's `routes.rs` doc comment, deviation 5, and
`mcp_server::tools::read::get_strategies`'s own doc comment for why it
is intentionally not wired into the stdio `ToolName` surface.
