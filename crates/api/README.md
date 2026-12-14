# `api`

HTTP twin of `mcp_server`'s tools (axum), for agents that prefer REST over
the stdio JSON-RPC transport. Same contract, same hard rules, same
dry-run default — see `mcp_server/README.md` for the shared playbook;
this crate only adapts the transport.

## Running it

```bash
MEMETRADER_DB_PATH=/tmp/memetrader-api.redb cargo run -p api --bin memetrader-api
```

Binds `127.0.0.1:8089` by default (`MEMETRADER_API_PORT` to change the
port, `MEMETRADER_API_BIND` for a full `host:port`). **Not a public
internet API by default** — nothing here listens on `0.0.0.0` unless the
owner explicitly overrides `MEMETRADER_API_BIND`.

On first run with no `MEMETRADER_API_TOKEN` set, the server mints a
fresh local token and prints it once to stderr:

```
memetrader-api: no MEMETRADER_API_TOKEN set; generated a local token for this run only (not persisted, not logged again): <uuid>
```

Every `/v1/*` route needs `Authorization: Bearer <token>`; `GET /health`
does not.

## Routes

One route per `mcp_server::ToolName` variant, same names, under
`/v1/tools/*`:

| Method | Path | Mirrors |
|---|---|---|
| GET | `/v1/tools` | `tools/list` |
| GET | `/v1/resources/playbook` | `resources/read` (playbook) |
| GET | `/v1/tools/get_policy_public` | `get_policy_public` |
| GET | `/v1/tools/get_pnl` | `get_pnl` |
| GET | `/v1/tools/get_positions` | `get_positions` |
| GET | `/v1/tools/get_ledger?since=<RFC3339>` | `get_ledger` |
| GET | `/v1/tools/get_audit_tail?since=<RFC3339>&limit=<n>` | `get_audit_tail` |
| POST | `/v1/tools/explain_action` | `explain_action` |
| POST | `/v1/tools/propose_trade` | `propose_trade` |
| POST | `/v1/tools/simulate_trade` | `simulate_trade` |
| POST | `/v1/tools/execute_trade` | `execute_trade` |
| POST | `/v1/tools/propose_launch` | `propose_launch` |
| POST | `/v1/tools/simulate_launch` | `simulate_launch` |
| POST | `/v1/tools/execute_launch` | `execute_launch` |
| POST | `/v1/tools/propose_post` | `propose_post` |
| POST | `/v1/tools/simulate_post` | `simulate_post` |
| POST | `/v1/tools/execute_post` | `execute_post` |
| GET | `/v1/tools/list_alphas?since=<RFC3339>` | `list_alphas` |
| POST | `/v1/tools/run_experiment` | `run_experiment` |
| POST | `/v1/tools/propose_promote` | `propose_promote` |

Plus one feed route that is not a tool (see `routes.rs` deviation 6):

| Method | Path | Reads |
|---|---|---|
| GET | `/v1/alerts?since=&min_severity=&audience=&category=&subject=&limit=&format=json\|jsonfeed\|atom` | the `alerts` crate (MEM-15): kill trips, safety re-checks, notices, shadow gate verdicts, inbox |

Every handler in `src/routes.rs` calls directly into the exact same
`mcp_server::tools::*` function the stdio transport (and `cli`) already
call — this crate never re-derives a tool's business logic, only its
request/response shape.

**There is no `set_caps`/`export_key`/`disable_kill`/`raise_launch_cap`
route anywhere in `routes::tool_router` — structural absence, not a
runtime filter, same as `mcp_server::tools::forbidden`. See
`lib.rs::tests::no_forbidden_tool_route_exists`.**

## Paper-only, same as every other surface

`execute_trade` refuses anything but `Mode::Paper`. `execute_launch`
refuses under the owner's default zero launch cap. `execute_post` has no
real posting dependency anywhere in `social` — `posted` is always
`false`. This crate adds no new capability beyond `mcp_server`'s own;
see that crate's README for the full paper-only rationale.

## Documented deviations

1. **`propose_launch`/`execute_launch` return [`routes::LaunchBundleView`]**,
   not the real `ix::IxBundle` directly — that type holds a
   `Vec<solana_program::Instruction>`, which does not implement
   `serde::Serialize`. The view is built from the real bundle
   (instruction count, program ids, explained accounts); nothing about
   the real `ix`/`launch` call is skipped or faked.
2. **`run_experiment` runs a bundled synthetic demo dataset**, the same
   one `cli research run` already runs — an arbitrary `dyn
   alpha::Experiment` cannot be expressed as a JSON request body (it is
   a trait, not data). The resulting `alpha::run_experiment`/
   `alpha::publish` call and its walk-forward IC are real; only the
   input dataset is fixed, not caller-supplied.
3. **Direct dependencies beyond FP-35's own named list** (`types`,
   `logredact`, `mcp_server`, `agents_runtime`): `storage`, `policy`,
   `positions`, `portfolio`, `monetization`, `social`, `launch`,
   `alpha`, `promote`, `walkfwd`, `ix`, `kill` — the same crates `cli`
   (FP-36) already had to add beyond its own named list, for the same
   reason: building a real `mcp_server::McpServer` and calling its
   mutating tools with real typed bodies needs them directly.

## Verifying it locally

```bash
export MEMETRADER_API_TOKEN=local-dev-token
MEMETRADER_DB_PATH=/tmp/memetrader-api-demo.redb cargo run -p api --bin memetrader-api &

curl -s http://127.0.0.1:8089/health
curl -s -H "Authorization: Bearer local-dev-token" http://127.0.0.1:8089/v1/tools/get_pnl
curl -s -H "Authorization: Bearer local-dev-token" "http://127.0.0.1:8089/v1/tools/get_ledger?since=2026-01-01T00:00:00Z"
```
