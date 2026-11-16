# policy

Load-only owner policy: caps, venues, budgets, monetization flags.

**Owner-only write. Agents do not edit `POLICY.toml`, and nothing in
this crate's public API can write one** — there is no save/export/set
function anywhere in `src/`. Copy `config.example.toml` to
`POLICY.toml` (or wherever `MEMETRADER_POLICY_PATH` points) and edit it
by hand.

## Caps are settings, not product limits

Per `DECISIONS.md` item 9: every cap, budget, and quota in this crate
is a **permissive owner-configurable setting**. The owner may set them
small or large, including effectively unlimited. Only three things in
this whole workspace are non-negotiable, and none of them live here:

- key isolation (`keystore`, FP-03)
- the signer process (`signer`, FP-04)
- the owner kill switch (`kill`, FP-05)

This crate's own one non-negotiable is narrower and purely structural:
a policy file must *name* a kill-switch path (`kill_switch_path`) for
`kill::FileKillSwitch` to use — see `tests/missing_kill_path_fails.rs`.
This crate does not itself enforce anything about the switch; it just
refuses to load a policy that forgot to say where it is.

## Loading

```rust
use policy::{FileSource, PolicySnapshot, PolicySource};

let policy = FileSource::from_env_or("POLICY.toml").load()?;
println!("max open positions: {}", policy.caps.max_open_positions);
```

## Live reload

```rust
use policy::{FileSource, PolicyHandle};

let handle = PolicyHandle::load(&FileSource::from_env_or("POLICY.toml"))?;
let _watcher = handle.start_watching("POLICY.toml")?; // keep alive to keep watching

// Anywhere else in the process, at any later time:
let caps = handle.caps(); // always reflects the most recent good edit
```

A bad edit (parse error, or a cleared `kill_switch_path`) is logged and
ignored — the handle keeps serving the last good snapshot rather than
leaving a running process with no policy at all.

## Public view

```rust
use policy::PolicySnapshot;

let view = policy.public_view(kill_switch_is_tripped); // from `kill::KillSwitch`
// `view` is `types::PublicPolicyView` — safe to hand to an MCP tool,
// the dashboard, or a log line. No cap, flag, or quota value in this
// crate is secret; this is just the one subset shape every surface
// agrees on.
```
