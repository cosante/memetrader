# kill

Owner kill switch. Non-negotiable. Default action on any doubt is to
stop new sends. Agents cannot clear it in the default build.

## How it works

The switch is one file: `data/KILL` (override with
`MEMETRADER_KILL_PATH`). Its mere existence on disk means every sender
in this workspace (`lander`, `signer`, `launch`, future `copy_trade`,
...) must refuse to sign or broadcast anything new. There is no
separate in-memory flag — every [`kill::KillSwitch::state`] call reads
the file fresh, so a trip survives a crash, a restart, or a completely
different process checking it.

## Owner runbook

Trip it (stop everything, right now):

```bash
cargo run -p kill --bin memetrader-kill -- trip "rugged on pump.fun, pulling it"
```

Check status:

```bash
cargo run -p kill --bin memetrader-kill -- status
```

Clear it — **only works if you built with `--features owner-unkill`**:

```bash
cargo run -p kill --bin memetrader-kill --features owner-unkill -- unkill
```

The default build (what every other binary in this workspace links)
does not have this command at all. Deliberately: an agent cannot talk
itself, or be talked, into clearing its own kill switch. If you need to
resume, you — the owner — rebuild or re-invoke with the feature on,
by hand.

## For other crates in this workspace

Depend on `kill` and hold `&dyn kill::KillSwitch`, never the concrete
`FileKillSwitch` with the `owner-unkill` feature enabled:

```rust
use kill::{FileKillSwitch, KillSwitch};

let switch = FileKillSwitch::at_default_path();
if switch.is_tripped()? {
    // refuse to sign/broadcast; see `trip.reason` via `switch.state()?`
    // for why, if you want to log or report it.
}
```

Trip it yourself from an automated detector (e.g. the future `policy`
or `risk` crates) with [`kill::PolicyBreachTrip`] or
[`kill::AutomatedTrip`] — both just build a [`kill::KillReason`]; there
is no special permission needed to trip it, only to clear it.

## Notify hook

`notify.rs` exposes [`kill::notify::TripObserver`] so a future
`report`/`notify` crate (FP-37/FP-38) can learn about a trip (e.g. to
message the owner) without `kill` depending on either of them. Until
then every trip is logged (redacted via `logredact`, like everything
else in this workspace) through the built-in
[`kill::notify::TracingTripObserver`].
