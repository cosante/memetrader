# Parabolic for ChatGPT (Apps SDK)

Three of Parabolic's 45 MCP tools carry an inline result card for the ChatGPT Apps SDK and for a
Claude custom connector's widget host (both read the same `_meta["openai/outputTemplate"]` / `ui://`
resource convention):

| Tool | Card | Data it renders |
| --- | --- | --- |
| `parabolic_launch` | `widgets/launch-card.html` | `launch::describe`'s JSON: verified badge, curve progress to graduation, dev fees, vesting, holder pool |
| `parabolic_buy` | `widgets/trade-card.html` | the simulate-first result `holder::buy` already returns (`sent`, `simulation_ok`, `compute_units`, `logs`, `sol_in`) |
| `parabolic_dev_record` | `widgets/dev-record-card.html` | `parabolic_index::records::dev_record`'s JSON: verification, launches, clean vs. early-exit, chapter |

Nothing here duplicates tool logic. The Rust side (`crates/parabolic_mcp/src/chatgpt.rs`) only adds
`_meta` to these 3 tools' `tools/list` entries and serves the 3 HTML files below as `resources/list`
/ `resources/read` — `include_str!`'d into the binary at compile time, so editing a card is editing
one file here and rebuilding; nothing to upload or path-resolve at runtime. Both transports
(`parabolic-mcp` stdio and `parabolic_mcp_http`) go through the same `protocol::handle`, so both serve
the same `_meta` and the same resources.

## Why only these 3 tools, and what each card is honest about

- **No separate Jupiter quote tool exists in this repo.** `parabolic_buy` builds and simulates (then,
  with `send=true`, sends) a transaction directly against the launch's own Meteora DBC curve — that is
  what the trade card shows ("Trade quote" before `send`, "Trade sent" after). A Jupiter-aggregated
  route, for a graduated coin trading off-curve on PumpSwap/DAMM v2/elsewhere, is not built; the card
  does not claim one.
- **Not yet non-custodial.** Every write tool in this server, `parabolic_buy` included, signs with the
  server's own `PARABOLIC_KEYPAIR` wallet, not a transaction the end user signs in their own wallet.
  The trade card says this plainly in a note rather than implying a Solana Pay / wallet-deep-link flow
  that does not exist yet. Building that (unsigned tx out, signature back in) is a separate item.
- **`parabolic_sell`** could reuse `widgets/trade-card.html` (its result shape is the same family: `sent`,
  `simulation_ok`, `compute_units`, `logs`) but was left out to keep this change to exactly the 3 tools
  the task named; add its `_meta` entry in `chatgpt.rs::widget_meta` in a later pass if wanted.

## Design

Apps SDK widgets are a sandboxed static HTML document (`text/html+skybridge`), not an Astryx/React
build — there is no bundler step inside the iframe the host loads. Each card is hand-written CSS using
Astryx's token *names and values* (`astryx docs tokens-color`, `tokens-radius`, CLI 0.7.25, read
2026-12-15): one accent (`--color-accent`, `#0064E0` / `#0171E3` dark), neutral surfaces, status colors
for verified/forfeited states, no gradients, no emoji, icon-only (a single colored dot, never a glyph
font). That is the real tradeoff, not Astryx's runtime running here.

## Verifying a card without a live ChatGPT/Claude connector session

There is no public URL for this server yet (no domain bought for Parabolic — see the main
`apps/parabolic/README.md` and `docs/PLAN-parabolic-platform.md`'s 2026-12-15 domain-safety entry), so
the only thing a local session can check is that the protocol surface is correct, not that ChatGPT's or
claude.ai's actual widget host renders the card:

```sh
cargo run -p parabolic_mcp --bin parabolic_mcp_http -- --listen 127.0.0.1:8793 &
npx @modelcontextprotocol/inspector --cli http://127.0.0.1:8793/mcp --transport http --method tools/list
# -> 45 tools; only parabolic_launch, parabolic_buy, parabolic_dev_record carry `_meta`
curl -s localhost:8793/mcp -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"ui://widget/parabolic-launch.html"}}'
```

Done 2026-12-15: ran exactly this against a live instance; all 3 `_meta` entries and all 3 resource
reads matched (`cargo test -p parabolic_mcp`: 7/7, including 4 new unit tests in `chatgpt.rs`). Also
hand-fed a real devnet `parabolic_launch` response (mint `6v2YHhMF…`) and a real `parabolic_buy`
simulate response into each widget's JS by inspection (field names line up: `curve.progress_pct`,
`dev_fees_sol.vested`, `sol_in`, `sent`, `logs`) and checked both HTML files parse
(`html.parser`) and their inline `<script>` is valid JS (`node --check`). Not done: an actual pixel
screenshot in a real browser engine — no Chromium binary was installed locally
(`npx playwright install` needs a network fetch not run here) — and an actual ChatGPT/claude.ai render,
which needs the public URL above.
