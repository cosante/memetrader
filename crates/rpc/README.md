# rpc

Multi-RPC client pool: send, confirm, account, and sim, with failover
and per-endpoint latency/error-rate stats. Speaks the standard Solana
JSON-RPC HTTP + WebSocket pubsub protocol directly over `reqwest` /
`tokio-tungstenite` — no `solana-client`/`solana-rpc-client` dependency,
to keep the build light; `solana-sdk` supplies the `Pubkey`/`Signature`
types used to validate requests and responses.

**This crate never signs anything.** `Sender::send_transaction` takes
an already-signed, base64 transaction from `signer` and is the only
function here that can put bytes on the wire toward a real outcome —
and only when called with [`types::Mode::Live`]. Every other mode
returns `SendResult::DryRun` before any network call happens at all.

## Listing endpoints

Set one group of env vars per endpoint, read by `config::endpoints_from_env`:

```bash
RPC_URL_PRIMARY=https://api.devnet.solana.com
RPC_KIND_PRIMARY=public_shared        # local | public_shared | dedicated
RPC_PRIORITY_PRIMARY=0                # lower tries first
RPC_WS_PRIMARY=wss://api.devnet.solana.com

RPC_URL_SECONDARY=https://your-dedicated-devnet-rpc.example/rpc?api-key=...
RPC_KIND_SECONDARY=dedicated
RPC_PRIORITY_SECONDARY=1
```

`Pool::from_env()` builds a pool from these directly. A future `ops`
crate (FP-41) is expected to also let the owner list endpoints in
`POLICY.toml` next to caps/venues — this crate's `config.rs` is the env
fallback either way, and `Endpoint`'s own `Debug` impl never prints a
URL (which may carry an API key as a query param), only the endpoint's
name/kind/priority.

## Failover

Every call goes through `Pool::call_with_failover`: endpoints are tried
healthy-first, lowest-priority-first, with a couple of retries per
endpoint before moving to the next. `Pool::endpoint_health()` /
`endpoint_metrics()` expose the live picture for a dashboard or the
future `report` crate.

## What this crate will never do

No key is read or logged here. No transaction is sent outside
`types::Mode::Live`. No MCP tool in a later crate may use this crate to
raise a cap or clear the kill switch — this crate has no idea the kill
switch or keystore exist.
