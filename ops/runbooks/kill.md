# Runbook: trip and clear the kill switch

Owner-only. No MCP tool, agent, or script anywhere in this workspace
can clear a trip — `kill::KillSwitch` (the trait every sender holds)
has no `untrip`/`clear` method at all, and the one concrete type that
does (`FileKillSwitch::untrip`) only exists when the `kill` crate is
built with the `owner-unkill` cargo feature, which no shipped binary
in `crates/*/Cargo.toml` enables by default.

## Check status

```sh
./target/release/memetrader-kill status
```

or, if nothing is built yet, just look for the file:

```sh
cat data/KILL 2>/dev/null && echo "TRIPPED" || echo "not tripped"
```

## Trip it (owner, or any automated caller via `kill::KillSource`)

```sh
./target/release/memetrader-kill trip "rugged on pump.fun"
```

This writes `data/KILL` (or `$MEMETRADER_KILL_PATH`) with a
`KillReason` and a UTC timestamp. Every sender in the workspace
(`lander`, `signer`, `launch`, ...) checks this file fresh on every
call — no in-process cache to go stale across a crash or restart, per
`kill`'s own module doc comment.

Automated callers (`policy` on a breach, `agents_runtime::anomaly` on
a denial/error spike — see `incident.md`) trip the same file the same
way, tagged `PolicyBreach`/`Automated` instead of `OwnerManual`;
`memetrader-kill status` shows which.

## Clear it (owner only — this is the one real override path)

The shipped binary has no `unkill` subcommand. To clear a trip, the
owner must rebuild `kill` (and anything statically linking it, i.e.
`memetrader-kill` itself) with the feature on, run it once, then go
back to the default build:

```sh
cargo run -p kill --bin memetrader-kill --features owner-unkill -- unkill
```

This is a deliberate speed bump, not a bug — see `kill`'s module doc
comment: "the default action on any doubt is to stop" and there is
"no confirmation step and no automatic rollback" on `trip`, so clearing
one should cost more than a single flag flip in a default build.

After clearing, confirm:

```sh
./target/release/memetrader-kill status   # should print "not tripped"
```

Do not restart `memetrader-signer`/`memetrader-api`/the paper engine
until status reads clean — `ops/scripts/start-all.sh` already refuses
to start anything while `data/KILL` exists.
