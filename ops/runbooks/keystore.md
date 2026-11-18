# Runbook: create and unlock the keystore

Owner-only. `keystore` is "the only crate in this workspace that holds
raw secret key bytes, and only in memory, only after a real unlock" —
no MCP tool, strategy, or agent-runtime code depends on it. See
`crates/keystore/README.md` for the full design; this runbook is the
actionable, owner-run version of that README's own documented snippet.

## Create a new store

```sh
# Pass the passphrase via an already-open fd, never argv (argv is
# visible to every other local process via /proc or `ps`).
exec 3< <(echo -n "<a real passphrase, not this placeholder>")
KEYSTORE_PATH=data/keystore.json \
KEYSTORE_PASSPHRASE_FD=3 \
cargo run -p keystore --example create-keystore
```

Refuses to run if: the passphrase is empty, a store already exists at
that path (point at a new path, or delete the old file yourself —
this crate never overwrites), or an existing file at that path is
readable/writable by anyone other than its owner. Prints only the new
key's public identity (base58 pubkey) — never secret bytes.

## List identities without unlocking

No passphrase needed — only the store's own cleartext `{id, pubkey}`
metadata is read. There is no shipped CLI binary for this yet;
`LockedStore::identities()` is a library call today — see
`crates/keystore/README.md`'s own "List identities without unlocking"
snippet (three lines of Rust) if a future task wants a CLI/example
wrapper for it, the same way this runbook added `create-keystore` for
the create path.

## Unlock (what `memetrader-signer` does on start)

`memetrader-signer` itself is the only process that should ever call
`LockedStore::unlock`. Starting it:

```sh
exec 3< <(echo -n "<the real passphrase>")
KEYSTORE_PATH=data/keystore.json \
KEYSTORE_PASSPHRASE_FD=3 \
SIGNER_ALLOWED_PROGRAMS=<comma-separated base58 program ids> \
./target/release/memetrader-signer
```

If `KEYSTORE_PASSPHRASE_FD` is unset, it blocks on stdin instead —
type the passphrase and press Enter. If `SIGNER_ALLOWED_PROGRAMS` is
unset or empty, the signer starts but denies every sign request
(fail-closed by design — see `crates/signer/src/main.rs`'s own startup
warning).

Confirm it is up without ever asking it for key material:

```sh
ops/scripts/health.sh   # "signer" section: pubkeys + tripped state only
```

## Never

- Never put a real passphrase in a `.service` file, a `docker-compose`
  `environment:` block, or any file this repo tracks.
- Never run `keystore::create_new` or `LockedStore::unlock` from an
  agent/MCP-facing binary — only `memetrader-signer`'s own `main.rs`
  and this runbook's owner-run `create-keystore` example call them.
