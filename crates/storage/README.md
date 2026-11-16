# storage

Embedded persistence for fills, positions, two-agent votes, the
monetization ledger, scored signals, and research report rows. `redb`
by default — a local, single-owner, ACID, copy-on-write embedded
key-value engine, no external database process to run. An optional
sqlite backend (`--features sqlite`) exports report rows for ad-hoc SQL
once a future `report` crate needs it; it is never the source of truth.

## Where data lives

Every memetrader binary opens its store with `storage::open(path)`,
where `path` is an owner-chosen file under `data/` (see the workspace
`.gitignore` — `data/` is never committed). A typical path:

```
data/memetrader.redb
```

`storage::open` creates the file and parent directory if absent, and
applies any pending migrations before returning. There is nothing to
run as a separate process — the whole store is one file.

## Collections

| Table | What it holds |
|---|---|
| `fills` | Executed fills and failed-send costs, per intent. |
| `positions` | Point-in-time position snapshots, per position id. |
| `votes` | Two-agent-agreement votes, TTL'd. |
| `ledger` | Monetization ledger rows (expected vs booked). |
| `signals` | Scored signals, with any raw evidence kept `Untrusted`. |
| `reports` | Denormalized report rows for `report`/`promote`. |
| `idempotency` | Claimed idempotency keys, so retries don't double-send. |

## Backing it up

```rust
storage::backup_to(&db, "data/backups/memetrader-2026-11-16.redb")?;
```

This copies a point-in-time-consistent snapshot of the live store to
`dest_path` while the process keeps using the original normally (it
works by pinning redb's MVCC snapshot with an open read transaction for
the duration of the file copy — see `src/backup.rs` for why that's
safe). Restore by pointing `storage::open` at the backup file directly,
or by copying it back over the live path while memetrader is stopped.

## Retention

`signals` (the "raw tick"-equivalent collection here) and expired
`votes` are the only collections this crate ever prunes — see
`prune_signals_before` / `prune_expired_votes` in `src/prune.rs`.
`fills`, `positions`, `ledger`, and `reports` are the audit trail and
are kept forever by this crate; retention policy for those, if any, is
a decision for a later crate (`ops`), not `storage`.

## What this crate will never do

No key is ever read or logged here, no MCP tool in a later crate may
use this crate to raise a cap or clear the kill switch, and this crate
never signs or sends anything — it is persistence only.
