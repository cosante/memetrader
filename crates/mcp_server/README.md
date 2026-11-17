# mcp_server

Primary operator interface: MCP tools and resources for Claude Code
and Grok Bot. The dashboard is secondary.

## One documented deviation from FP-34's own spec

FP-34 names `rmcp` as this crate's external MCP SDK. This build speaks
the real MCP JSON-RPC 2.0 wire protocol by hand (`McpServer::handle_request`
in `lib.rs`) — `initialize`, `tools/list`, `tools/call`,
`resources/list`, `resources/read` — instead of pulling in the SDK.
Same shape as `rpc`'s own documented avoidance of `solana-client`: a
small, fixed method surface, on a RAM-constrained single-build-at-a-time
machine.

## Transport coverage, honestly

Every **read-only** tool (`get_policy_public`, `get_pnl`,
`get_positions`, `get_ledger`, `get_audit_tail`, `explain_action`) and
`list_alphas` dispatch for real over stdio today.

Every **mutating** tool (`propose_trade`/`execute_trade`,
`propose_launch`/`execute_launch`, `propose_post`/`execute_post`,
`run_experiment`, `propose_promote`) has a fully real, fully tested
implementation in `tools::*` — exercised directly by this crate's own
unit tests and by `cli` (FP-36) in-process — but the stdio transport
itself does not yet parse their (richer) typed JSON parameters; calling
one of them over `tools/call` returns an honest
`McpError::Refused("... call it directly through cli ...")`, not a
silent no-op or a panic. This is a real, current limitation, not a
hidden one — see `lib.rs::handle_tool_call`'s own doc comment.

## Paper-only, structurally

- `tools::trade::execute_trade` refuses anything but `Mode::Paper` and
  only ever books a realized fill into `monetization`'s ledger — it
  never constructs a `lander::Lander`, never opens a signer socket or
  an RPC connection.
- `tools::launch::execute_launch` delegates to
  `launch::DefaultLauncher::build_create_checked`, which refuses by
  default (`max_launches_per_day = 0`).
- `tools::post::execute_post` delegates to `social::Poster`, which has
  no HTTP client anywhere in that crate.

## Forbidden, structurally

There is no `set_caps`/`export_key`/`disable_kill`/`raise_launch_cap`
variant anywhere in `tools::ToolName` — see `tools::forbidden` and
`tests/forbidden_absent.rs`.
