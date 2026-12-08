# Static security review: zostaff/pumpfunbots-reverse

Reviewed: 17 November 2026, Europe/Istanbul.
Repo: https://github.com/zostaff/pumpfunbots-reverse.git
Clone: shallow, read-only, on the box at `source/`
HEAD: 717ca4c38d02fd8d3d22843312a040fbe2d77960 (message: "restyle README with dot-matrix covers")
Method: static review only. The repo was not installed, built, or executed. `npm install` was not run. No Node or Python entrypoint was started. Git hooks were left as sample files and were not executed.

## Verdict

**Clean of the usual hidden-malware patterns**, with important design risks. No wallet drainer, key exfiltration, obfuscated payload, unexpected destination host, or project-level install hook was found in the reviewed source.

The clone is therefore copied to this folder as `source/` for reading only. Do not `npm install`, do not fund `keys/`, and do not run the bots. memetrader should not vendor this tree as an execution path.

## What was checked

- Full file tree, excluding `.git` objects
- `package.json` and `package-lock.json` for preinstall / postinstall / prepare / prepublish scripts
- `lib/`, `bots/`, and `research/` for private-key handling, network calls, child processes, `eval` / `Function`, encoding tricks, and fee or tip transfers
- Hardcoded Solana pubkeys versus official pump.fun and Jito addresses
- Presence of committed secrets, `.env` files, or a `keys/` directory
- Git hooks in the clone

## Findings that were not malware

### No project install hook

`package.json` scripts are only `trade`, `monitor`, `sniper`, `copy`, and `analytics` (plain `node ...` entrypoints). There is no `preinstall`, `postinstall`, or `prepare` script on the project itself. A scan of the lockfile found no install-like scripts on the root package.

The lockfile marks `hasInstallScript` on transitive native packages typical of the Solana / `ws` stack (`bigint-buffer`, `bufferutil`, `utf-8-validate`). Those were not installed or run in this review, so their install scripts were not executed or line-audited. That is one reason not to `npm install` this tree casually.

`lib/ws.mjs` imports `ws`, but `ws` is not a direct dependency in `package.json`. That is sloppy packaging, not an hidden package.

Declared direct dependencies are ordinary: `@solana/web3.js`, `@solana/spl-token`, `bs58`. Lockfile tarball URLs point at `registry.npmjs.org`.

### No obfuscation, eval, or unexpected hosts

No `eval`, `new Function`, `child_process`, `atob` of long strings, or WebAssembly loader turned up in project source. Research scripts use `fetch` against `https://api.mainnet-beta.solana.com`. Bot WebSocket clients derive `wss://` from the configured RPC URL. The analytics dashboard calls local `GET /api/stats`. README badges point at github and shields.io. No Discord webhooks, Telegram bots, ngrok, pastebin, or similarly odd destinations were found in the code.

### Hardcoded addresses matched official programs, not a hidden fee wallet

The only `SystemProgram.transfer` in the project is the Jito tip helper in `lib/tx.mjs`. The eight tip accounts in `lib/constants.mjs` match Jito's published mainnet tip-payment accounts (Jito `getTipAccounts` / on-chain address docs).

Hardcoded program IDs match well-known official addresses:

- pump.fun program `6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P`
- pump.fun fee recipient `CebN5WGQ4jvEPvsVU4EoHEpgzq1VV7AbCJ5tGLDMDSRp`
- PumpSwap AMM `pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA`
- standard Token, Token-2022, ATA, System, Rent, ComputeBudget, and WSOL accounts

`PUMP_FEE_RECIPIENT` is defined but not referenced in the buy/sell instruction builders, which include `PUMP_FEE_CONFIG` instead. That is incompleteness or a possible correctness bug in unofficial ix layout, not a transfer to a stranger wallet. Unofficial instruction data can still fail, take the wrong fee path, or lose funds if it is wrong. That is a safety issue, not evidence of a skimmer in this review.

No committed `.env`, key files, or secrets. `.gitignore` already excludes `node_modules/`, `.env`, `keys/`, and `data/`. Git hooks in the clone are only the default `*.sample` files.

### Private-key handling is plaintext, local, and not exfiltrated in source

`lib/wallet.mjs` generates a Keypair and writes the raw secret-key byte array as JSON to `keys/<name>.json` with mode `0600`. `loadKeypair` reads that file back. The `show` command prints only the public key. Nothing in the reviewed source posts that file, emails it, or sends it to a remote host.

This is still a poor key design: unencrypted secret keys on disk, easy to log or back up by mistake, and far short of memetrader's `keystore` + `signer` rules. Anyone who runs `generateKeypair` and later runs a live bot is one leaked file away from a drained wallet. That is why this review says "clean of hidden malware" and also "do not run it."

## Design and fund-safety risks (not hidden malware)

1. **Mainnet by default.** `lib/config.mjs` falls back to `https://api.mainnet-beta.solana.com` if `.env` is missing. This is not a devnet default.
2. **Live send is opt-out.** The sniper and several other bots use `--dry-run` as a flag. Omitting it sends real transactions, as the article itself recommends once a wallet is funded.
3. **Unofficial instruction builders.** Buy/sell data and account metas are hand-rolled from reverse-engineered layouts. If those layouts are stale or wrong, transactions can fail or lose funds. memetrader's plan requires official program docs / SDKs for `ix`.
4. **No policy, simulation gate, or owner kill switch.** SIGINT is the only stop. There is no SpendGuard, no signer isolation, and no append-only audit log.
5. **Analytics server** binds a local HTTP port (default 3000) and serves a static dashboard. Source reviewed did not show an open proxy to the keystore, but any local server should still be treated as untrusted until run in a sandbox (which this review did not do).
6. **Research scripts** (`research/victims.py` and related) are on-chain analysis, including counterparties and "victim" labelling. They talk to the public Solana RPC in source form. They were not executed.

## What this review cannot claim

- Runtime behaviour after `npm install` (native install scripts in transitive deps were not run)
- That unofficial pump.fun V3 layouts are correct today
- That a later commit on GitHub remains clean; this review is of the shallow clone at the hash above
- That funding a wallet generated by this repo is safe

## Recommendation for memetrader

Keep the clone as documentation and as a lead for `decode` / `alpha` research. Do not install it, do not import its ix builders, and do not use its wallet module. Rebuild any adopted behaviour in Rust behind `keystore`, `signer`, `policy`, `simulate`, and `kill`.
