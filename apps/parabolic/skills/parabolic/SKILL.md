---
name: parabolic
description: Launch a coin on Solana as a verified builder with Parabolic, check a builder or a launch, manage a locked launch (escrowed tokens, vested fees), or claim a holder share after a dump. Use when the user mentions Parabolic, a verified launch, launching a token or memecoin as a builder, Superteam-verified devs, a Meteora DBC launch, dev fee vesting, or claiming from a rugged launch.
---

# Parabolic

Parabolic makes a coin launch something holders can trust. The builder proves who they are, then locks their creator fees and their own tokens in the Parabolic program on Solana:
- creator fees from the Meteora bonding curve vest to the builder over 30+ days,
- the builder's tokens sit in escrow; they can take back at most their sell allowance (max 20%),
- taking the rest early (a dump) sends the unvested fees and every later fee to holders and revokes the builder's verification for good.

All tools come from the `parabolic` MCP server and sign with the user's local Solana wallet (`PARABOLIC_KEYPAIR`, default `~/.config/solana/id.json`).

## Launching as a builder

1. `parabolic_check_builder` with their GitHub username. Show the score, tier and any `disqualifying_reasons` plainly. Superteam Earn wins count most; a Superteam profile must link the same GitHub.
2. `parabolic_link_wallet`, then post the file as a public gist from their GitHub account. If `gh` is logged in, run the returned `post_with` command after the user agrees; otherwise give them the file.
3. `parabolic_request_verification`. On refusal, show the reason; do not retry within 10 minutes.
4. `parabolic_create_launch` creates the coin on Meteora's Dynamic Bonding Curve (Parabolic's partner config) and makes the dev's first buy in the same transaction; agree name, symbol, metadata URL and first-buy size with the user first. The first buy is what the lock escrows. Then, right away, `parabolic_lock_launch` with the mint (pool and config are derived). Pick vesting (default 90 days, minimum 30) and sell allowance (default 10%, maximum 20%) with the user; explain both before sending.
5. `parabolic_launch` to watch it: vested fees, escrowed tokens, allowance left.

Managing: `parabolic_claim_dev_fees` for vested fees, `parabolic_release_tokens` for the allowance.

Before launch day: `parabolic_schedule_launch` announces name, symbol and time (verified devs only); followers get alerts at 24 h, 1 h and launch time.

Proof of shipping (optional, makes the launch more credible): `parabolic_set_milestones` ties a share of the dev's fees to milestones by a deadline; the verifier attests each shipped milestone; unshipped ones pay holders after the deadline. `parabolic_milestones` shows the plan.

The builder's public record: `parabolic_badge` (proofs, level) and `parabolic_dev_record` (every launch and how it ended). Chapters: see the `parabolic-chapter` skill.

## Holders and trading agents

See the `parabolic-holder` and `parabolic-agent` skills. In short: `parabolic_holder_positions`, `parabolic_claim_holder_share`, `parabolic_report_dump`; agents use `parabolic_agent_policy` and `parabolic_feed`.

## Rules for every write

- Call it first without `send` (simulation only). Show the user what it does and the simulation result. Call again with `send: true` only after they say yes.
- If a simulation fails, explain the error from the logs; never send.
- `parabolic_exit_lock` before vesting ends forfeits the pool and permanently revokes the builder's verification. Say this in one plain sentence and get an explicit yes first.
- Never ask for or print a private key or seed phrase.
