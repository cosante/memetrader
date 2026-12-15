# Parabolic for Claude Code

Verified coin launches on Solana, run from Claude Code. Builders prove who they are (Superteam Earn, GitHub, launch history), launch on Meteora's bonding curve, and lock their creator fees and tokens in the Parabolic program, so a dump pays holders instead of the dev.

## Install

1. Build the MCP server (Rust 1.85+):
   ```sh
   cargo install --path crates/parabolic_mcp   # from the repo root
   ```
2. Add the plugin to Claude Code:
   ```sh
   claude plugin marketplace add ./apps/parabolic
   claude plugin install parabolic@parabolic
   ```
   Or only the MCP server: `claude mcp add parabolic -- parabolic-mcp`

The server signs with your Solana CLI wallet (`~/.config/solana/id.json`, or set `PARABOLIC_KEYPAIR`). It talks to Solana devnet by default (`PARABOLIC_RPC_URL`) and to the Parabolic API you set in `PARABOLIC_API_URL` (no default: `parabolic.trade` is to be acquired if Parabolic wins the Long Tail hackathon, not owned yet, so tools that need the API fail with "set PARABOLIC_API_URL" until it is set). New coins are created on the Meteora DBC partner config in `PARABOLIC_DBC_CONFIG` (or a tool's `dbc_config` argument; on devnet it defaults to Parabolic's config `EmKbesHeeLybwp5n7x6x5QT4BLEdHriBWZaw6e6d9QH`: 80 SOL graduation, 25 to 400 SOL market cap, 80% of supply on the curve and the unsold rest burned, a 50% fee at open falling to 1% within five minutes, the dev's own create-time buy at 1%, graduated liquidity locked for good); a config is refused unless it quotes in SOL, takes fees in SOL, gives the creator a fee share, mints SPL tokens and graduates to DAMM v2.

`parabolic_create_launch`/`parabolic_lock_launch` also take `pad=pump_fun` (default stays
`meteora_dbc`) to launch on pump.fun's own bonding curve instead. Tokens escrow and vest exactly
like a DBC launch (same `initialize_pool`), and the coin's pump.fun creator is the dev pool's own
PDA, named at create time: pump.fun's creator fees are harvested into the dev pool and vest or
forfeit like a DBC launch's. Fees from trades before the lock wait on pump.fun until it; a coin
that is never locked never pays them out. (pump.fun launches made before 2026-12-15 still pay their
fees to the dev's wallet.) **Known
gap, real and devnet-confirmed, not a stub bug on this program's side**: a `pad=pump_fun` first
buy (`first_buy_sol > 0`) currently fails on-chain inside pump.fun's own `Buy` instruction with
`BuybackFeeRecipientMissing` — a real pump.fun fee feature (confirmed live on mainnet via Jupiter's
own routing, not devnet noise) whose per-call recipient-selection rule this project could not
safely reverse-engineer; `first_buy_sol=0` (create with no buy) works end to end today. Full
evidence: `docs/VENUE-RESEARCH-2026-12-15.md`.

## Ask Claude

- "Am I eligible for a verified launch? My GitHub is ..."
- "Launch $PCHK: name Parabolic Check, first buy 0.5 SOL"
- "Lock my launch: mint ..., 90 days vesting, 10% allowance"
- "How is launch ... doing?"
- "Claim my share of ..."

Every transaction is simulated first and sent only after you say yes.

## Remote MCP (Claude custom connector, ChatGPT Apps SDK)

`parabolic-mcp` above is stdio-only, for Claude Code's local plugin. A Claude custom connector or a
ChatGPT Apps SDK app instead needs a server reachable over HTTP: `parabolic_mcp_http` is the same 45
tools over Streamable HTTP (MCP spec 2025-06-18) — `POST /mcp` for JSON-RPC, `GET /mcp` for the
server-initiated SSE stream, `DELETE /mcp` to end a session (`crates/parabolic_mcp/src/transport_http.rs`).

```sh
cargo run -p parabolic_mcp --bin parabolic_mcp_http -- --listen 127.0.0.1:8793
```

Auth today is a bearer token, `PARABOLIC_MCP_TOKEN`: every request needs `Authorization: Bearer
<token>`, or the server runs open (fine on loopback in development; set it before this has a public
URL). This is an OAuth-ready placeholder, not real OAuth. The next step, once this server is behind a
public URL (an owner step — no domain is bought for Parabolic yet, see the domain-safety note above),
is a real OAuth 2.1 flow with dynamic client registration, as Claude's and ChatGPT's remote-connector
onboarding expects, replacing the bearer token (or layering on top of it during a transition).

### ChatGPT (Apps SDK)

`parabolic_launch`, `parabolic_buy` and `parabolic_dev_record` carry `_meta["openai/outputTemplate"]`
pointing at one of 3 inline result cards (`ui://widget/parabolic-{launch,trade,dev-record}.html`),
served over the same Streamable HTTP transport above via `resources/list` / `resources/read`. Cards,
why only these 3 tools, and what each one is honest about not doing yet (no Jupiter quote tool exists;
`parabolic_buy` is not non-custodial): `apps/parabolic/chatgpt/README.md`.

To register with ChatGPT, point an Apps SDK app (an MCP server connection in the ChatGPT developer
console) at the `parabolic_mcp_http` URL above — the same thing a Claude custom connector needs (next
section). **This needs a public URL first** (owner step, no domain bought yet, see above); there is no
code-side blocker. Once a public URL exists: `bearer_token` (or the OAuth flow once that replaces it)
goes in the connector's auth config, not in this repo.

### Claude custom connector (claude.ai)

Same server, same requirement: claude.ai's "Add custom connector" (Settings → Connectors) takes a
remote MCP URL over Streamable HTTP — exactly `parabolic_mcp_http`'s `/mcp` endpoint — plus, for a
private connector, the bearer token or (once built) the OAuth client credentials. claude.ai is a widget
host for the same `ui://` resources ChatGPT's Apps SDK uses, so the same 3 cards render there with no
extra work. **Needs the public URL** (owner step); point claude.ai's connector form at
`https://<the-public-host>/mcp` once it exists.

### OpenAI Codex (MCP in `~/.codex/config.toml`)

`apps/parabolic/codex/config-snippet.toml` — paste its `[mcp_servers.parabolic]` block into
`~/.codex/config.toml` (or run `codex mcp add parabolic --url http://127.0.0.1:8793/mcp`, which writes
the identical block; confirmed live, 2026-12-15, `codex mcp get parabolic` round-tripped
`transport: streamable_http`, `url`). Codex's CLI/TUI has no Apps SDK widget host, so it calls the
exact same 47 tools as every other client but renders their JSON as text, ignoring `_meta`. Point `url`
at a running `parabolic_mcp_http` instance (loopback for local dev; swap in the public URL once one
exists — same owner step as above). Not verified end-to-end: a live `codex exec` session against this
config failed on every model tried (`gpt-5.6-sol`, `gpt-5.5`, `gpt-5-codex`, `gpt-5.1-codex`, `o3`) with
`ERROR: the '<model>' model is not supported when using Codex with a ChatGPT account` — reproduced even
on a no-tool `"ping"` prompt, so it is this machine's Codex/ChatGPT-account model gate, unrelated to
Parabolic or this config; `codex mcp add`/`codex mcp get`/`codex mcp remove` against the config
(connection-level, no model call) all worked correctly.
