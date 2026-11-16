# logredact

Tracing layer that redacts keys, seeds, passphrases, and zk material from
every log line, for every memetrader binary.

## Install in a binary

Call `logredact::install` once, as early as possible in `main()`, before
any other code logs anything:

```rust
fn main() -> anyhow::Result<()> {
    let config = logredact::RedactConfig::new();
    // Optionally add owner-supplied deny substrings (not secrets
    // themselves — wallet nicknames, internal codenames, etc.):
    // config.deny("some-internal-label");
    logredact::install(config)?;

    tracing::info!("memetrader binary starting");
    Ok(())
}
```

From then on every `tracing::info!`/`warn!`/`error!`/... call in the
process is written through the redacting layer: the built-in
[`PatternSet`] and the config's deny list both run on the fully rendered
line before it reaches stdout.

## Wrapping a value that is itself a secret

Don't rely on text-pattern matching alone for something that genuinely is
key material. Wrap it in `Sensitive<T>` at the point it is created (the
keystore, the signer) so it can never be printed by accident even if it
is logged with `{:?}` directly, with no `PatternSet` in the loop:

```rust
use logredact::Sensitive;
use zeroize::Zeroize;

let signing_key: Sensitive<[u8; 32]> = Sensitive::new(raw_bytes);
tracing::debug!(?signing_key); // prints `Sensitive(<redacted>)`, nothing else

// Only the signer calls this, deliberately, right before it needs the bytes:
let real_bytes = signing_key.expose_secret();
```

## Composing a custom subscriber

If a binary builds its own `tracing_subscriber::registry()` instead of
calling `install`, add `RedactLayer` the same way any other layer is
added:

```rust
use tracing_subscriber::layer::SubscriberExt;

let subscriber = tracing_subscriber::registry()
    .with(logredact::RedactLayer::new(logredact::RedactConfig::new()).stdout_layer());
tracing::subscriber::set_global_default(subscriber)?;
```

## What gets redacted

- PEM-style private key blocks (`-----BEGIN ... PRIVATE KEY-----`).
- `private_key=...`, `secret_key: ...`, `passphrase=...` keyword/value pairs.
- `sk-...` and `APEX-...` tokens.
- A base58 blob directly preceded by a `secret`/`keypair`/`private` keyword.
- bip39-style seed/mnemonic phrases (12-24 lowercase words after `seed`/`mnemonic`).

## What stays visible, on purpose

Plain public keys, mint addresses, and transaction signatures with no
secret/keypair/private keyword nearby — operators need those to debug.
See `tests/allows_pubkeys.rs`.

## Testing with this crate in another crate's tests

Use `logredact::testutil::{capture_redacted, CaptureBuf}` to assert on
exactly what the redacting layer would have written, without touching
stdout or the process-global subscriber:

```rust
let buf = logredact::testutil::CaptureBuf::new();
let _guard = logredact::testutil::capture_redacted(logredact::RedactConfig::new(), buf.clone());
tracing::info!("private_key=should-not-appear");
assert!(!buf.contents().contains("should-not-appear"));
```
