# ops

FP-41: how the owner runs this workspace's real binaries on one machine
— locally for dev, or as `systemd` units on a box. No cloud requirement
for v1; the `docker/` tree is optional, for the non-signer components
only. This tree is operator scaffolding, not a product crate — nothing
here is `cargo`-built; the `scripts/` are plain POSIX shell, the
`systemd/`/`docker/` files are plain config text. `cargo check
--workspace` / `clippy` / `fmt --check` stay clean because this tree
adds no `[workspace] members` entry (the two tiny `.rs` examples this
session added live under already-shipped crates — `crates/signer/
examples/signer-health.rs`, `crates/keystore/examples/create-keystore.rs`
— and are covered by that workspace's own existing `cargo check/
clippy/fmt` across all crates, not a new member).

## The six real processes

| Binary | Crate | What it is | Default bind/path |
|---|---|---|---|
| `memetrader-signer` | `signer` | Unlocks the keystore, signs over a local Unix socket. Never run in a container that is reachable off-box. | `SIGNER_SOCKET_PATH` (default `data/signer.sock`) |
| `memetrader-mcp` | `mcp_server` | stdio MCP server — one JSON-RPC line in, one out. No socket to bind; agents spawn it. | stdin/stdout |
| `memetrader-api` | `api` | HTTP twin of the MCP tools, local-agent-token gated. | `127.0.0.1:8089` (`MEMETRADER_API_BIND`/`MEMETRADER_API_PORT`) |
| `memetrader` (cli `paper`) | `cli` | The "ingest+engine loop" for v1: `memetrader paper` runs the whole pipeline once, end to end, against a recorded tick fixture, and exits. There is no long-running `engine` daemon crate yet — `cli paper` is today's real substitute; `memetrader-engine.service` below runs it on a timer instead of as a forever-loop. | writes `data/reports/*`, `data/memetrader.redb` |
| `memetrader-kill` | `kill` | Owner-only CLI: `status` / `trip [note]`. No `unkill` subcommand exists in a default build — clearing a trip needs the `owner-unkill` cargo feature, which no shipped binary enables. | reads/writes `MEMETRADER_KILL_PATH` (default `data/KILL`) |
| `memetrader report today\|path` | `report` (via `cli`) | Builds today's daily P&L markdown + JSON report. | `data/reports/` |

Every path above defaults relative to the workspace root (`cwd` when
the binary starts) — the `systemd` units below set `WorkingDirectory`
explicitly so this holds regardless of who starts the service.

## Running by hand (dev)

```sh
ops/scripts/start-all.sh      # checks POLICY.toml + data/KILL first
ops/scripts/health.sh         # signer pubkeys, api /health, mcp liveness, ingest lag
ops/scripts/stop-all.sh       # stops what start-all.sh started; never deletes data/KILL
ops/scripts/backup-store.sh ~/memetrader-backups
```

## Running as systemd units (box)

```sh
sudo cp ops/systemd/*.service ops/systemd/*.timer /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now memetrader-signer memetrader-mcp memetrader-api memetrader-report.timer
```

`memetrader-engine.service` is `Type=oneshot` (it is `cli paper`, which
runs once and exits) — start it directly or put it behind its own
timer the same way `memetrader-report.timer` already wraps
`memetrader-report.service`. See each unit file's own comments.

## Running continuously on this Mac (launchd, not systemd)

The one real long-running daemon in this workspace today is
`memetrader-shadow` (crate `shadow`, FP/task "Coder LIVE" 2026-12-06):
polls the same free public sources the TS bot polls, runs the real
`risk` gates, opens paper-only positions, journals every decision to
`data/shadow/shadow.sqlite3`. It never signs, never sends — see
`crates/shadow/README.md`. This Mac uses `launchd`, not `systemd`, so
its unit lives at `ops/launchd/com.memetrader.shadow.plist`:

The checked-in plist is a template (`__REPO_ROOT__`/`__HOME__`
placeholders, no machine-specific path baked in) — substitute at
install time:

```sh
sed -e "s#__REPO_ROOT__#$(pwd)#g" -e "s#__HOME__#$HOME#g" \
  ops/launchd/com.memetrader.shadow.plist > ~/Library/LaunchAgents/com.memetrader.shadow.plist
launchctl load ~/Library/LaunchAgents/com.memetrader.shadow.plist
launchctl list | grep com.memetrader.shadow
tail -f ~/Library/Logs/memetrader-shadow.out.log
```

Low priority by design (`Nice 10`, `ProcessType Background`) — see the
plist's own header comment for the full install/stop/proof commands.

## What this tree will never do

No unit or script bakes a secret — the keystore passphrase reaches
`memetrader-signer` only via `KEYSTORE_PASSPHRASE_FD` (a file
descriptor, set up by `systemd`'s `LoadCredential=`/owner's own shell,
never a literal in a unit file) or interactive stdin, per
`keystore::read_passphrase`. `memetrader-signer`'s socket is never
published past `127.0.0.1`/a Unix socket — no unit here opens a public
port for it, and `ops/docker/compose.yaml` does not publish the signer
container's socket to the host network at all. No script here can trip
the kill switch (only `memetrader-kill trip`, owner-run) or clear one
(`unkill` is not in a default build). No dashboard/API route started
by this tree binds anything but `127.0.0.1` by default. See
`runbooks/` for the owner-only procedures.
