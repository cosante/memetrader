# Env vars — names and where they live, never values

Every value below belongs in an owner-edited file outside this repo
(`/etc/memetrader/*.env` on a box, or a local `.env` the owner's shell
sources for dev — this repo's own `.gitignore` already excludes
`.env*`). **Never commit a real value anywhere under this tree** — the
`ops/systemd/*.service` units reference these only by name, via
`EnvironmentFile=-/etc/memetrader/<unit>.env` (the leading `-` means
"don't fail if the file is missing", so a fresh box without the file
yet still starts with safe built-in defaults rather than refusing to
boot).

## Paths (safe to set; no secret value)

| Var | Read by | Default if unset |
|---|---|---|
| `MEMETRADER_DB_PATH` | `cli`, `api`, `mcp_server` bins | `./data/memetrader.redb` |
| `MEMETRADER_POLICY_PATH` | `policy`, `mcp_server`, `cli` | `./POLICY.toml` (falls back further to `policy::Caps::conservative_default()` if that file is also missing) |
| `MEMETRADER_KILL_PATH` | `kill` | `./data/KILL` |
| `KEYSTORE_PATH` | `keystore`, `signer` | `data/keystore.json` |
| `SIGNER_SOCKET_PATH` | `signer` (bind) + any `SignerClient` caller | `data/signer.sock` |
| `MEMETRADER_API_BIND` | `memetrader-api` | `127.0.0.1:8089` (or set `MEMETRADER_API_PORT` alone to change just the port) |
| `MEMETRADER_NOTICE_DIR` | `notify` (file channel) | `data/notices` |
| `MEMETRADER_CAMPAIGNS_PATH` | `airdrop` | owner-edited `CAMPAIGNS.toml` |
| `MEMETRADER_REFERRALS_PATH` | `referrals` | owner-edited `REFERRALS.toml` |
| `MEMETRADER_TELEBOT_CONFIG_PATH` | `telebot` | owner-edited config path |

## Secrets (value must live only in an owner-edited file, 0600, never in this repo)

| Var | Read by | Notes |
|---|---|---|
| `MEMETRADER_API_TOKEN` | `api` | Bearer token every `/v1/*` route (not `/health`) requires. If unset, `memetrader-api` mints and logs one random token per process start — fine for a single-owner dev box, not for a long-running service where the owner wants a stable token across restarts. |
| `KEYSTORE_PASSPHRASE_FD` | `signer` (via `keystore::read_passphrase`) | **Not a passphrase value** — the *number* of an already-open file descriptor the passphrase was piped onto. Never set this to the literal passphrase text. If unset, the signer blocks on stdin instead. |
| `SIGNER_ALLOWED_PROGRAMS` | `signer` | Comma-separated base58 program ids this signer will sign a transaction touching. Empty (unset) means the signer denies every sign request — fail-closed, not fail-open. |
| `MEMETRADER_NOTIFY_EMAIL_ENABLED` / `MEMETRADER_NOTIFY_EMAIL_TO` | `notify` | Owner-gated; `notify` has no SMTP/HTTP dependency in its `Cargo.toml` at all, so even with these set this build structurally cannot send an email — see `plans/memetrader.md`'s `notify` entry. |
| `MEMETRADER_TELEGRAM_BOT_TOKEN` | `telebot`, `signals::telegram` | Telegram bot token. |
| `MEMETRADER_X_BEARER_TOKEN` | `signals::x` | X API bearer token. |
| `APEX_API_KEY` / `APEX_API_SECRET` | `apex` | ApeX Omni credentials — no real account exists yet for this project (see `crates/apex/README.md`). |
| `APEX_NETWORK` | `apex` | `mainnet`/`testnet` selector, not itself secret. |

## What is never an env var

There is no `PADRE_PRIVATE_KEY`-shaped variable anywhere in this
workspace's own `crates/` — that key lives in the owner's separate
`~/products/.env` for the unrelated Padre wallet bot, outside this
repo and outside everything this `ops/` tree starts. No script or
unit in this tree reads, forwards, or logs it.
