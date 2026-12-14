# dev_sells

Did this wallet sell this mint? Reads real `getTransaction` JSON and
finds the wallet's trades of the mint on:

- **pump.fun** (bonding curve): `TradeEvent` from pump.fun's own log
  frame, or from its `emit_cpi!` self-call when logs are truncated.
- **Raydium CP-Swap** (CPMM, where LaunchLab coins graduate): the swap
  instruction names the trader, `SwapEvent` gives the amounts
  (`decode::cp_swap_trades_from_tx`).

Failed transactions are ignored. Read-only: the RPC client has exactly
`getSignaturesForAddress` and `getTransaction`.

```sh
# From saved transactions
memetrader-dev-sells --wallet <dev> --mint <mint> --tx-file tx1.json --tx-file tx2.json

# From your own RPC (read-only), newest 200 of the wallet's transactions
MEMETRADER_RPC_URL=https://<your-rpc> memetrader-dev-sells --wallet <dev> --mint <mint> --rpc

# Also feed each sell into the alerts inbox (owner-only by default)
memetrader-dev-sells --wallet <dev> --mint <mint> --rpc --inbox data/alerts/inbox.jsonl
```

Exit code `3` when a sell was found, `0` when none, `1` on error, so a
keeper or a timer can branch on it. Transactions that could not be read
are listed under `unreadable`, never silently dropped.

Not yet run against a real mainnet transaction (the machine this was
written on cannot reach a Solana RPC). Run it once on a known dev sell
and compare with an explorer before a badge relies on it.
