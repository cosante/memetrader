# signer

Separate process that unlocks the keystore and signs transaction bytes.
Non-negotiable trust boundary. No keys over MCP.

**Agents never run this binary or import `keystore` themselves.** Every
other crate in this workspace (`lander`, `launch`, `agents_runtime`,
every MCP tool) talks to a running `memetrader-signer` process only
through [`signer::SignerClient`](src/client.rs), whose wire types
(`SignRequest`/`SignResponse`) have no field that could carry a key —
see `tests/client_sees_no_secrets.rs`.

## Owner runbook

Start the daemon (reads the keystore passphrase from an already-open
fd, or stdin — never a CLI argument, see `keystore::read_passphrase`):

```bash
exec 3< /path/to/passphrase-file
KEYSTORE_PASSPHRASE_FD=3 \
KEYSTORE_PATH=~/.memetrader/keystore.json \
SIGNER_SOCKET_PATH=data/signer.sock \
SIGNER_ALLOWED_PROGRAMS=<comma-separated base58 program ids> \
cargo run -p signer --bin memetrader-signer
```

It prints the socket path it bound and then blocks, accepting one
connection per request. Stop it with Ctrl-C, or trip the kill switch
(`cargo run -p kill --bin memetrader-kill -- trip "..."`) to make it
refuse every new `sign` request without stopping the process — the
owner decides separately whether to also stop the process.

`SIGNER_ALLOWED_PROGRAMS` is deny-by-default: leave it unset and this
process refuses to sign anything referencing any program at all. Set
it before any real (even paper-mode) caller expects a signature.

## For other crates in this workspace

```rust
use signer::{SignRequest, SignerClient};

let client = SignerClient::connect_default()?; // or ::connect(path)
let response = client.sign(SignRequest {
    key_id: "default".to_string(),
    message: compiled_transaction_message_bytes,
    referenced_programs: vec![program_id.to_string()],
    idempotency_key: Some(intent_id.to_string()),
})?;
// response.signature, response.pubkey — both base58, both already
// public once broadcast; nothing secret ever crossed this call.
```

`client.health()` reports which pubkeys are unlocked and whether the
kill switch is tripped, never anything secret.

## What this process will refuse, and why

- **Kill switch tripped** (`kill::KillSwitch::is_tripped`, checked on
  every `sign` request, read fresh from `data/KILL` each time): no new
  signatures until the owner's switch is clear. There is no code path
  in this crate (default build) that clears it.
- **Program not on `SIGNER_ALLOWED_PROGRAMS`**: a request can reference
  any program ids it wants, but if even one isn't on the allowlist the
  whole request is denied — see `allowlist.rs`.
- **Unknown `key_id`**: the request named a key this process's
  unlocked session doesn't hold.

## ApeX / venue header signing

`apex_sign.rs` signs a generic venue header payload (nonce +
timestamp + opaque body) with the same raw key material, entirely
inside this process — the signature leaves, the key byte never does.
It does not wrap any real venue's private API; that integration is a
later crate's job (`venues`/`apex`, FP-23/FP-24).
