# keystore

Encrypted on-disk keystore. The only crate in this workspace that holds
raw secret key bytes, and only in memory, only after a real unlock.

**Agents never call this crate directly.** No MCP tool, strategy, or
agent-runtime code should depend on `keystore`. The owner's own tooling
(a CLI, or the `signer` crate's bootstrap) is the only caller. This
crate has no export function and never will — the only way a secret key
leaves it is wrapped inside an [`UnlockedSession`](src/session.rs),
which only [`signer`](../signer) (FP-04) should hold.

## Owner operations

### Create a new store

```rust
use keystore::{create_new, KeyId, KeystorePath};

let path = KeystorePath::from_env_or("~/.memetrader/keystore.json")?;
let passphrase = keystore::read_passphrase("KEYSTORE_PASSPHRASE_FD")?;
let identity = create_new(&path, &passphrase, KeyId::default())?;
println!("new key: {identity}"); // prints only the public key
```

Refuses to run if:
- the passphrase is empty,
- a store already exists at that path (use a new path, or the owner
  deletes the old file themselves — this crate never overwrites),
- the path already has a file on it that is readable or writable by
  anyone other than its owner.

### List identities without unlocking

```rust
use keystore::{Keystore, KeystorePath, LockedStore};

let locked = LockedStore::load(KeystorePath::from_env_or("~/.memetrader/keystore.json")?)?;
for (id, identity) in locked.identities()? {
    println!("{id}: {identity}");
}
```

No passphrase is asked for or needed — only the cleartext public-key
metadata in the store file is read.

### Unlock

```rust
use keystore::{Unlock, KeystorePath, LockedStore};

let locked = LockedStore::load(KeystorePath::from_env_or("~/.memetrader/keystore.json")?)?;
let passphrase = keystore::read_passphrase("KEYSTORE_PASSPHRASE_FD")?;
let session = locked.unlock(&passphrase)?; // zeroized on drop
```

Hold `session` for as little time as possible. It is not `Clone` on
purpose.

## Passphrase input

Set `KEYSTORE_PASSPHRASE_FD` to the number of an already-open file
descriptor (the owner's shell wrapper does `exec 3<passphrase_file`,
then exports `KEYSTORE_PASSPHRASE_FD=3`) before starting the process, or
pipe the passphrase on stdin. **Never** pass it as a command-line
argument — argv is visible to every other local process.

## File layout

One JSON file: cleartext `{id, pubkey}` pairs for every key (so listing
never needs a passphrase), plus one Argon2id + XChaCha20-Poly1305
sealed blob holding every key's raw secret bytes. Written atomically —
a temp file is written and `fsync`'d, then `rename`'d over the real
path, so a crash at any point leaves either the old file or the fully
written new file, never something in between.

## ACL

`acl.rs` defines the policy for which local UNIX peer may ask for an
unlock session (same uid as whoever owns the keystore file, optionally
restricted to a specific executable path). The actual socket server
lives in `signer` (FP-04); this crate only answers "is this peer
allowed", so both `signer` and any future transport share the same
tested decision.
