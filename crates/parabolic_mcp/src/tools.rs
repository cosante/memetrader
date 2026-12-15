//! The Parabolic tool surface: schemas for `tools/list`, dispatch for
//! `tools/call`. Handlers live in `builder` (identity) and `launch`
//! (pools). A handler error becomes an `isError` result the model can read.

use std::str::FromStr;

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;

pub use crate::ctx::Ctx;
use crate::{builder, community, guards, holder, launch, market_data, rescue, venues};

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
    read_only: bool,
    destructive: bool,
}

fn send_prop() -> Value {
    json!({ "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." })
}

fn mint_prop() -> Value {
    json!({ "type": "string", "description": "The coin's mint address" })
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "parabolic_schedule_launch",
        description: "Announce a launch ahead of time: the local wallet (an actively verified dev) signs name, symbol and time; followers get countdown alerts at 24h, 1h and launch time. Needs the Parabolic API (PARABOLIC_API_URL).",
        schema: || json!({ "type": "object", "required": ["name", "symbol", "at"], "properties": {
            "name": { "type": "string", "maxLength": 32 },
            "symbol": { "type": "string", "maxLength": 10 },
            "at": { "type": "string", "description": "Launch time, RFC 3339 (e.g. 2026-12-20T18:00:00Z) or unix seconds" }
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_feed",
        description: "Parabolic's public transparency feed, oldest first after a cursor: new verified launches, locks, fee harvests, dev claims, unlocks, early exits, holder payouts, dev sells, launch countdowns. verified_only=true instead returns the current allowlist of verified mints (for trading agents that refuse anything else).",
        schema: || json!({ "type": "object", "properties": {
            "after": { "type": "integer", "default": 0, "description": "Return items after this id (use next_after from the last call)" },
            "mint": { "type": "string" },
            "dev": { "type": "string" },
            "limit": { "type": "integer", "default": 50, "maximum": 200 },
            "verified_only": { "type": "boolean", "default": false }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_check_claim",
        description: "Check what is real about a handle, wallet or coin. Handle: Superteam Earn wins claimed vs announced, and whether a Parabolic-verified wallet is linked. Wallet: on-chain verification and every Parabolic launch (early lock exits flagged). Coin: locked verified launch, on the Parabolic curve but never locked, or not a Parabolic launch. Each line has a verdict and a proof link.",
        schema: || json!({ "type": "object", "required": ["q"], "properties": {
            "q": { "type": "string", "description": "Earn/GitHub handle, wallet address or coin mint" },
            "claimed_wins": { "type": "integer", "minimum": 0, "description": "Number of Earn wins the person claims, to check against the record" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_badge",
        description: "A builder's public badge: level (unverified, verified_builder, shipper, chapter_endorsed, rug_flag) and one line per fact, each with a proof link: signed wallet-GitHub gist, GitHub profile, Superteam Earn wins, Earn payouts matched on chain into the linked wallet, Parabolic launches, rug flags. Defaults to the local wallet.",
        schema: || json!({ "type": "object", "properties": {
            "wallet": { "type": "string", "description": "Wallet; default: the local wallet" },
            "github": { "type": "string", "description": "GitHub username the wallet signed a link gist for" },
            "earn": { "type": "string", "description": "Superteam Earn username (its profile must link the same GitHub)" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_check_builder",
        description: "Score a builder for a verified launch: Superteam Earn wins, GitHub proof, past launches (rugs, serial launching), plus whether their wallet link gist and on-chain verification exist. Defaults to the local wallet.",
        schema: || json!({ "type": "object", "required": ["github"], "properties": {
            "github": { "type": "string", "description": "GitHub username (also used for the Superteam Earn profile)" },
            "wallet": { "type": "string", "description": "Wallet to check; default: the local wallet" },
            "known_mints": { "type": "array", "items": { "type": "string" }, "description": "Mints this wallet launched before" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_link_wallet",
        description: "Sign the wallet-to-GitHub link with the local wallet. Returns the file to post as a public gist (the exact `gh gist create` command is included). Signs a message only; no transaction.",
        schema: || json!({ "type": "object", "required": ["github"], "properties": {
            "github": { "type": "string", "description": "GitHub username that will own the gist" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_request_verification",
        description: "Ask Parabolic to verify the local wallet for `github`. Automatic: it checks the score, the wallet link gist and the launch gate, then writes the on-chain verification. Post the parabolic_link_wallet gist first.",
        schema: || json!({ "type": "object", "required": ["github"], "properties": {
            "github": { "type": "string", "description": "GitHub username holding the wallet link gist" }
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_launch",
        description: "One launch's state: bonding-curve progress to graduation (SOL raised, price, market cap), verified badge, vesting, dev fees vested/claimable, escrowed tokens and sell allowance left, holder and ecosystem buckets. With `wallet`, also that wallet's holder claim if one is live.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "wallet": { "type": "string", "description": "Holder wallet to check a claim for" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_launches",
        description: "List launches in the Parabolic program: verified (live, DBC attached), forfeited, and not yet attached.",
        schema: || json!({ "type": "object", "properties": {
            "limit": { "type": "integer", "default": 50, "minimum": 1, "maximum": 500 }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_create_launch",
        description: "Create the coin, on Meteora's bonding curve (pad=meteora_dbc, default: Parabolic's DBC partner config, SOL quote, graduates to DAMM v2) or on pump.fun's own bonding curve (pad=pump_fun), and make the dev's first buy in the same transaction. Only for verified wallets. Then lock it with parabolic_lock_launch (same pad): until then it is not a verified launch.",
        schema: || json!({ "type": "object", "required": ["name", "symbol"], "properties": {
            "name": { "type": "string", "maxLength": 32 },
            "symbol": { "type": "string", "maxLength": 10 },
            "uri": { "type": "string", "maxLength": 200, "description": "Metadata JSON URL (image, description, links)" },
            "pad": { "type": "string", "enum": ["meteora_dbc", "pump_fun"], "default": "meteora_dbc", "description": "Which venue's bonding curve to create the coin on" },
            "website": { "type": "string", "description": "https URL written to the pool's Meteora metadata, which terminals can show (meteora_dbc only)" },
            "logo": { "type": "string", "description": "https image URL for the pool's Meteora metadata (meteora_dbc only)" },
            "first_buy_sol": { "type": "number", "default": 0, "minimum": 0, "description": "SOL the dev buys with right after creation; these tokens are what the lock escrows" },
            "min_tokens_out": { "type": "integer", "default": 1, "minimum": 0, "description": "Raw token units the first buy must return at least (meteora_dbc only)" },
            "dbc_config": { "type": "string", "description": "DBC partner config; default: PARABOLIC_DBC_CONFIG (meteora_dbc only)" },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_lock_launch",
        description: "Lock a launch: open the pool (moves the wallet's whole balance of the coin into escrow, fixes vesting and sell allowance). pad=meteora_dbc (default) also hands the Meteora DBC pool's creator role to Parabolic and attaches it, so this program later harvests the dev's DBC creator fees automatically; pad=pump_fun only escrows the tokens (pump.fun has no equivalent creator-fee hand-off yet, so the dev still claims pump.fun's own creator fees directly). The wallet must be verified and (meteora_dbc) the DBC pool already created. The pool's ecosystem (Superteam) share goes to ecosystem_treasury if given, else to the wallet's chapter's registered pool_wallet if it is an endorsed member of one (checked live; needs PARABOLIC_API_URL), else to the program default — the response always says which (ecosystem_treasury, chapter_backed).",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "pad": { "type": "string", "enum": ["meteora_dbc", "pump_fun"], "default": "meteora_dbc", "description": "Must match the pad parabolic_create_launch used for this mint" },
            "dbc_pool": { "type": "string", "description": "The Meteora DBC virtual pool; default: derived from the mint and config (meteora_dbc only)" },
            "dbc_config": { "type": "string", "description": "The DBC pool's config; default: PARABOLIC_DBC_CONFIG (meteora_dbc only)" },
            "vesting_days": { "type": "integer", "default": 90, "minimum": 30, "description": "Linear vesting of the dev's fee share" },
            "sell_allowance_bps": { "type": "integer", "default": 1000, "minimum": 0, "maximum": 2000, "description": "Share of the escrowed tokens the dev may take back, in bps" },
            "token_account": { "type": "string", "description": "Token account holding the dev's coins; default: the wallet's associated account" },
            "ecosystem_treasury": { "type": "string", "description": "Override where the ecosystem share goes; must already be admin-approved (register_treasury) or the program refuses. Default: the wallet's endorsed chapter's pool_wallet, else the program default" },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_release_tokens",
        description: "Take back escrowed tokens up to the sell allowance. Does not forfeit anything.",
        schema: || json!({ "type": "object", "required": ["mint", "amount"], "properties": {
            "mint": mint_prop(),
            "amount": { "type": "integer", "minimum": 1, "description": "Raw token units (before decimals)" },
            "destination": { "type": "string", "description": "Token account to receive; default: the wallet's associated account" },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_exit_lock",
        description: "Take the whole escrow back and end the lock. Forfeits the pool: unvested fees and every later fee go to holders. Before vesting ends it also revokes the builder's verification permanently.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "destination": { "type": "string", "description": "Token account to receive; default: the wallet's associated account" },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: true,
    },
    Tool {
        name: "parabolic_claim_dev_fees",
        description: "Claim the dev's vested, unclaimed fee share (SOL) to the local wallet.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_claim_holder_share",
        description: "Claim the local wallet's share of a forfeited launch, using the live snapshot proof from the Parabolic API.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_set_milestones",
        description: "Proof-of-shipping vesting for your launch (dev only, once): gate part of your fee share on milestones you name (a tagged release, a live deploy, N users). Each one the verifier attests unlocks its slice at once; whatever is unattested at the deadline goes to holders. Returns the plan hash to publish.",
        schema: || json!({ "type": "object", "required": ["mint", "milestones"], "properties": {
            "mint": mint_prop(),
            "milestones": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 8, "description": "What will ship, one line each, checkable by a third party" },
            "gated_pct": { "type": "integer", "minimum": 1, "maximum": 100, "default": 30, "description": "Share of the dev fee bucket gated on milestones" },
            "deadline_days": { "type": "integer", "minimum": 1, "default": 90 },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_milestones",
        description: "A launch's proof-of-shipping plan: milestones attested (with evidence hashes), deadline, the gated share, what the dev has unlocked and what went to holders.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": mint_prop() }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_report_dump",
        description: "Report a dump the escrow cannot see (sibling-wallet sells, coordinated wallets). One open report per launch. If the verifier confirms and the admin does not veto within 24h, anyone executes it: the dev's escrow is burned, verification revoked, the unvested dev share goes to holders and up to 10% of it to you.",
        schema: || json!({ "type": "object", "required": ["mint", "evidence"], "properties": {
            "mint": mint_prop(),
            "evidence": { "type": "string", "description": "Transaction links, wallets and what they did. Its sha256 goes on chain; keep the exact text." },
            "send": send_prop()
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_dump_report",
        description: "The dump report on a launch, if any: status (filed, confirmed, executed), reporter, evidence hash, bounty and when it becomes executable.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": mint_prop() }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_funding_graph",
        description: "Rug history by funding (Solana mainnet, read-only): who first funded a wallet, which other wallets the same funder paid around that time, and which of them launched pump.fun coins or farm launches. Exchange-shaped funders are reported as hubs and not followed. Every link carries its transfer signature.",
        schema: || json!({ "type": "object", "required": ["wallet"], "properties": {
            "wallet": { "type": "string", "description": "Mainnet wallet to check" },
            "window_days": { "type": "integer", "minimum": 1, "maximum": 60, "default": 7 }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_chapters",
        description: "The chapter leaderboard: every builder chapter ranked by the Wilson 95% lower bound of its clean-launch rate (a clean launch never exited its lock before vesting ended), with members, endorsed members, launches, early exits, fees to devs, payouts to holders and the chapter pool.",
        schema: || json!({ "type": "object", "properties": {} }),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_chapter",
        description: "One chapter: its leaderboard row, every member with their signed join and the lead's signed endorsement, and its Launch Friday picks.",
        schema: || json!({ "type": "object", "required": ["chapter"], "properties": {
            "chapter": { "type": "string", "description": "Chapter slug, e.g. from parabolic_chapters" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_join_chapter",
        description: "Join a chapter as a builder: the local wallet signs a join message (no transaction, no money). One chapter per wallet; joining another moves you and clears any endorsement.",
        schema: || json!({ "type": "object", "required": ["chapter"], "properties": {
            "chapter": { "type": "string" }
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_endorse_member",
        description: "Chapter leads only: endorse a member builder by signing with the local wallet, which must be the chapter's registered lead. Endorsed verified builders show as chapter_endorsed on their badge.",
        schema: || json!({ "type": "object", "required": ["chapter", "dev"], "properties": {
            "chapter": { "type": "string" },
            "dev": { "type": "string", "description": "The member's wallet" }
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_pick_launch_friday",
        description: "Chapter leads only: pick the chapter's one Launch Friday slot for a week, a member's scheduled launch planned on that Friday (UTC). Signed with the local wallet; one pick per chapter per Friday.",
        schema: || json!({ "type": "object", "required": ["chapter", "friday", "schedule_id"], "properties": {
            "chapter": { "type": "string" },
            "friday": { "type": "string", "description": "YYYY-MM-DD, a Friday" },
            "schedule_id": { "type": "integer", "description": "From parabolic_scheduled_launches" }
        }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_scheduled_launches",
        description: "Upcoming launches verified devs announced with parabolic_schedule_launch: id, dev, name, symbol and time.",
        schema: || json!({ "type": "object", "properties": {} }),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_dev_record",
        description: "A dev's credit record from chain history: verification, every locked launch with how it ended (still locked, vested, early exit, executed dump report), milestone plans and attestations, dump reports, chapter. Defaults to the local wallet.",
        schema: || json!({ "type": "object", "properties": {
            "wallet": { "type": "string" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_holder_positions",
        description: "For a holder: every Parabolic launch the wallet holds, its share of supply, whether the dev exited early, what holders of that coin have been credited, and what this wallet already received. Defaults to the local wallet; claim with parabolic_claim_holder_share.",
        schema: || json!({ "type": "object", "properties": {
            "wallet": { "type": "string" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_launch_holders",
        description: "A launch's holders, largest first, with share of supply and the dev's own wallet marked.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "limit": { "type": "integer", "default": 50, "maximum": 500 }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_launch_trades",
        description: "A launch's bonding-curve trades, newest first, with the dev's own trades marked. Page back with before_slot.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "limit": { "type": "integer", "default": 50, "maximum": 500 },
            "before_slot": { "type": "integer" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_stats",
        description: "Totals from the index: with a mint, that launch's trades, traders, volume, fees, harvests and holders, plus its CoinGecko market once indexed; without one, the platform's verified devs, launches, early exits, volume, fees to devs and what holders were credited and paid.",
        schema: || json!({ "type": "object", "properties": {
            "mint": mint_prop()
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_coingecko_market",
        description: "A coin's live market from CoinGecko's Onchain DEX API (mainnet): USD price, FDV, market cap, 24h volume, total liquidity across its pools, and its deepest pools with DEX, reserve, volume, price change and last-hour buyers vs sellers, plus plain cautions (thin liquidity, wash-like churn, sell pressure). Works on any Solana mint, Parabolic launch or not. A fresh bonding-curve coin CoinGecko has not indexed yet returns indexed=false. Data by CoinGecko API.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": mint_prop(),
            "min_liquidity_usd": { "type": "number", "default": 10000, "minimum": 0, "description": "Liquidity floor for the thin-liquidity caution" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_agent_policy",
        description: "For trading agents: the one-line Parabolic policy (trade only verified launches) and an allow/refuse decision with a reason for each mint given, from the live verified list. Each verified mint also carries its CoinGecko market (price, liquidity, 24h volume); with min_liquidity_usd, a verified mint whose CoinGecko liquidity is under the floor, or not indexed, is refused too.",
        schema: || json!({ "type": "object", "properties": {
            "mints": { "type": "array", "items": { "type": "string" }, "description": "Mints the agent wants to trade" },
            "min_liquidity_usd": { "type": "number", "minimum": 0, "description": "Also refuse verified mints with less CoinGecko liquidity than this (USD). Default: no floor, market data attached only" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_buy",
        description: "Buy a live verified launch on its Meteora curve with the local wallet. Refuses forfeited, unattached or graduated launches. Simulate first; send=true needs min_tokens_out (the simulated amount less your slippage).",
        schema: || json!({ "type": "object", "required": ["mint", "sol"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "sol": { "type": "number", "description": "SOL to spend" }, "min_tokens_out": { "type": "integer", "minimum": 0, "description": "Slippage floor in raw token units; required to send" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_sell",
        description: "Sell tokens of a Parabolic launch back into its Meteora curve with the local wallet. Simulate first; send=true needs min_lamports_out.",
        schema: || json!({ "type": "object", "required": ["mint", "amount"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "amount": { "type": "integer", "minimum": 1, "description": "Raw token units to sell" }, "min_lamports_out": { "type": "integer", "minimum": 0, "description": "Slippage floor in lamports; required to send" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_holder_claims",
        description: "Claimable holder payouts with merkle proofs (parabolic_holder_positions shows indexed holdings): every Parabolic launch where a wallet has a live holder payout (forfeited dev share or expired milestones), each proof checked against the on-chain root. Defaults to the local wallet.",
        schema: || json!({ "type": "object", "properties": { "wallet": { "type": "string", "description": "Holder wallet; default: the local wallet" } }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_push_holder_share",
        description: "Pay a holder their snapshot share without their signature (the local wallet pays the receipt rent). Anyone can run it; the proof is checked against the on-chain root first.",
        schema: || json!({ "type": "object", "required": ["mint", "holder"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "holder": { "type": "string" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_harvest_fees",
        description: "Move a launch's unclaimed creator fees into its dev pool, where they vest to the dev or forfeit to holders: Meteora's for a DBC launch, pump.fun's creator vault for a pump.fun launch. Permissionless crank; the local wallet pays the fee.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_expire_milestones",
        description: "After a launch's milestone deadline passes with milestones unattested, credit the gated dev share to holders. Permissionless crank; refused before the deadline.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_deposit_fee",
        description: "Add SOL to a launch's dev pool from the local wallet (a tip or an off-platform fee share). It vests and forfeits under the same rules as harvested fees. Refused on forfeited launches.",
        schema: || json!({ "type": "object", "required": ["mint", "sol"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "sol": { "type": "number" }, "send": { "type": "boolean", "default": false, "description": "false: sign and simulate only. true: send after a successful simulation." } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_vet_mint",
        description: "Deep on-chain vet of one mint (parabolic_agent_policy only reads the API allowlist): reads the dev pool and dump-report accounts directly from chain (Parabolic launch or not, forfeited, Meteora pool attached, escrow, open dump report) and returns allow/deny with every reason, plus cautions from the market cross-check on mainnet (wash volume, RugCheck dangers, a different dev shown, stray pools; cautions never flip the chain verdict); deep=true adds the dev wallet's mainnet funding graph (slow, about a minute).",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "deep": { "type": "boolean", "default": false } }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_venue_links",
        description: "Where a coin trades: its pages on Axiom, GMGN, BullX, Terminal (Padre), Photon, DexScreener, Jupiter, Solscan and pump.fun (pump.fun mints), using the launch's own Meteora pool when it is a Parabolic launch; with wallet, that wallet's pump.fun, GMGN and Solscan pages. Each link says whether its URL format is verified. No network calls to the venues.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" }, "wallet": { "type": "string" } }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_market_check",
        description: "What the trading terminals show about a coin (via Jupiter and DexScreener, the data Axiom, Uxento and GMGN display) against Parabolic's chain record: the dev shown vs the verified dev, the shown dev's mint count (serial launcher at 5+), mint/freeze authority, organic share of 24h volume (under 10% = bot or wash trading), top-holder and dev supply share, launchpad label, any pool outside the launch's Meteora pool, and RugCheck's risk report (each \"danger\" risk is a warning; score and locked-LP share as context). Warnings first; mainnet only.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": { "mint": { "type": "string", "description": "The coin's mint address" } }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_recent_dbc_watch",
        description: "Newest Meteora DBC (met-dbc) mints Jupiter sees, each flagged for a serial-launching dev wallet: Jupiter's own dev_mints count (serial at 5+), plus, on mainnet, a live on-chain check of that wallet's own recent pump.fun bonding-curve launches. Not limited to Parabolic's own launches; it is fine for this to come back empty (Jupiter's newest 30 mints are not always Meteora DBC).",
        schema: || json!({ "type": "object", "properties": {} }),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_export_trackers",
        description: "Every dev with a live verified Parabolic launch as a GMGN wallet-tracker import (JSON, max 2,000) and an address,name CSV for other trackers, so their next launch shows up in the terminal people already watch.",
        schema: || json!({ "type": "object", "properties": {} }),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_launchpad_identity",
        description: "The launchpad's name on Meteora's chain (DBC partner metadata for the partner config's fee claimer), which terminals and dashboards read instead of a bare config address. Reads it; with name (and https website/logo) creates it once, signed by the fee claimer. Simulate first; send=true to write.",
        schema: || json!({ "type": "object", "properties": { "dbc_config": { "type": "string", "description": "DBC partner config; default PARABOLIC_DBC_CONFIG" }, "name": { "type": "string", "maxLength": 200 }, "website": { "type": "string" }, "logo": { "type": "string" }, "send": { "type": "boolean", "default": false } }}),
        read_only: false,
        destructive: false,
    },
    Tool {
        name: "parabolic_rescue_check",
        description: "Rescue flow, step 1 (mainnet, read-only): for a coin that already rugged outside Parabolic, RugCheck's own report plus the creator wallet's funding-graph history (who funded it, who else that funder paid, which of them is a serial launcher), and a holder snapshot built from the mint's own recent transactions (not full history: a truncated note says so on an old or heavily traded mint). Never claims a dump beyond what RugCheck and the funding graph actually show.",
        schema: || json!({ "type": "object", "required": ["mint"], "properties": {
            "mint": { "type": "string", "description": "The outside (non-Parabolic) mint that rugged" },
            "window_days": { "type": "integer", "minimum": 1, "maximum": 60, "default": 7, "description": "Funding-graph sibling window, days either side" },
            "max_signatures": { "type": "integer", "minimum": 50, "maximum": 1000, "default": 300, "description": "Mint signatures read for the holder snapshot" }
        }}),
        read_only: true,
        destructive: false,
    },
    Tool {
        name: "parabolic_rescue_relaunch_build",
        description: "Rescue flow, step 2: builds (never signs, never sends) a legitimate team's relaunch — the same lock instructions parabolic_lock_launch uses for new_mint under new_dev — plus an airdrop of up to 10% of rescue_fund_sol to the rugged coin's real holders (rescued_mint), pro rata, refusing any wallet parabolic_rescue_check's funding graph ties to the rugger (reason given, never silently dropped). Gated: refuses unless acknowledge_unsigned=true. The new team signs the lock instructions, rescue_fund signs the airdrop transfers; this tool itself never holds a key.",
        schema: || json!({ "type": "object", "required": ["acknowledge_unsigned", "rescued_mint", "new_dev", "new_mint", "new_dev_token_account", "ecosystem_treasury", "rescue_fund", "rescue_fund_sol"], "properties": {
            "acknowledge_unsigned": { "type": "boolean", "description": "Must be true: confirms you understand this only builds unsigned instructions" },
            "rescued_mint": { "type": "string", "description": "The outside mint that rugged; its holders are re-checked here, not trusted from a prior call" },
            "pad": { "type": "string", "enum": ["meteora_dbc", "pump_fun"], "default": "pump_fun" },
            "new_dev": { "type": "string", "description": "The relaunch team's verified wallet" },
            "new_mint": { "type": "string", "description": "The relaunch's new coin" },
            "new_dev_token_account": { "type": "string", "description": "new_dev's token account holding the new coin's supply to lock" },
            "dbc_pool": { "type": "string", "description": "Required when pad=meteora_dbc" },
            "dbc_config": { "type": "string", "description": "Required when pad=meteora_dbc" },
            "vesting_days": { "type": "integer", "default": 90 },
            "allowed_sell_bps": { "type": "integer", "default": 1000, "maximum": 2000 },
            "ecosystem_treasury": { "type": "string", "description": "Must already be an active TreasuryRegistration" },
            "rescue_fund": { "type": "string", "description": "Wallet funding the airdrop; it signs the transfer instructions, not this tool" },
            "rescue_fund_sol": { "type": "number", "description": "Lamports available in rescue_fund; the airdrop is capped at airdrop_pct of this" },
            "airdrop_pct": { "type": "integer", "default": 10, "maximum": 100, "description": "Capped at 10% regardless (the same bounty-bps cap this program already uses)" },
            "min_balance": { "type": "integer", "default": 0, "description": "Old-coin raw-unit balance below which a holder is skipped" },
            "window_days": { "type": "integer", "minimum": 1, "maximum": 60, "default": 7 },
            "max_signatures": { "type": "integer", "minimum": 50, "maximum": 1000, "default": 300 }
        }}),
        read_only: false,
        destructive: false,
    },
];

pub fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|t| {
            let mut tool = json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": {
                    "readOnlyHint": t.read_only,
                    "destructiveHint": t.destructive,
                    "openWorldHint": true,
                },
            });
            // ChatGPT Apps SDK / Claude connector widgets: only the 3 tools
            // with an inline result card get `_meta`; every other tool is
            // unchanged (see `crate::chatgpt`).
            if let Some(meta) = crate::chatgpt::widget_meta(t.name) {
                tool["_meta"] = meta;
            }
            tool
        })
        .collect()
}

/// `tools/call` result: the handler's JSON as text, or an error result.
pub async fn call(ctx: &Ctx, name: &str, args: &Value) -> Value {
    let out = match name {
        "parabolic_check_builder" => builder::check_builder(ctx, args).await,
        "parabolic_badge" => builder::badge(ctx, args).await,
        "parabolic_schedule_launch" => builder::schedule_launch(ctx, args).await,
        "parabolic_feed" => builder::feed(ctx, args).await,
        "parabolic_check_claim" => builder::check_claim(ctx, args).await,
        "parabolic_link_wallet" => builder::link_wallet(ctx, args),
        "parabolic_request_verification" => builder::request_verification(ctx, args).await,
        "parabolic_launch" => launch::status(ctx, args).await,
        "parabolic_launches" => launch::list(ctx, args).await,
        "parabolic_create_launch" => launch::create(ctx, args).await,
        "parabolic_lock_launch" => launch::lock(ctx, args).await,
        "parabolic_release_tokens" => launch::release(ctx, args).await,
        "parabolic_exit_lock" => launch::exit(ctx, args).await,
        "parabolic_claim_dev_fees" => launch::claim_dev(ctx, args).await,
        "parabolic_claim_holder_share" => launch::claim_holder(ctx, args).await,
        "parabolic_set_milestones" => guards::set_milestones(ctx, args).await,
        "parabolic_milestones" => guards::milestones(ctx, args).await,
        "parabolic_report_dump" => guards::report_dump(ctx, args).await,
        "parabolic_dump_report" => guards::dump_report(ctx, args).await,
        "parabolic_funding_graph" => guards::funding_graph(ctx, args).await,
        "parabolic_chapters" => community::chapters(ctx, args).await,
        "parabolic_chapter" => community::chapter(ctx, args).await,
        "parabolic_join_chapter" => community::join_chapter(ctx, args).await,
        "parabolic_endorse_member" => community::endorse_member(ctx, args).await,
        "parabolic_pick_launch_friday" => community::pick_launch_friday(ctx, args).await,
        "parabolic_scheduled_launches" => community::scheduled_launches(ctx, args).await,
        "parabolic_dev_record" => community::dev_record(ctx, args).await,
        "parabolic_holder_positions" => community::holder_positions(ctx, args).await,
        "parabolic_launch_holders" => community::launch_holders(ctx, args).await,
        "parabolic_launch_trades" => community::launch_trades(ctx, args).await,
        "parabolic_stats" => community::stats(ctx, args).await,
        "parabolic_agent_policy" => community::agent_policy(ctx, args).await,
        "parabolic_coingecko_market" => market_data::coingecko_market(ctx, args).await,
        "parabolic_buy" => holder::buy(ctx, args).await,
        "parabolic_sell" => holder::sell(ctx, args).await,
        "parabolic_holder_claims" => holder::holder_claims(ctx, args).await,
        "parabolic_push_holder_share" => holder::push_holder_share(ctx, args).await,
        "parabolic_harvest_fees" => holder::harvest_fees(ctx, args).await,
        "parabolic_expire_milestones" => holder::expire_milestones(ctx, args).await,
        "parabolic_deposit_fee" => holder::deposit_fee(ctx, args).await,
        "parabolic_vet_mint" => holder::vet_mint(ctx, args).await,
        "parabolic_venue_links" => venues::venue_links(ctx, args).await,
        "parabolic_market_check" => venues::market_check(ctx, args).await,
        "parabolic_recent_dbc_watch" => venues::recent_dbc_watch(ctx, args).await,
        "parabolic_export_trackers" => venues::export_trackers(ctx, args).await,
        "parabolic_launchpad_identity" => venues::launchpad_identity(ctx, args).await,
        "parabolic_rescue_check" => rescue::check(ctx, args).await,
        "parabolic_rescue_relaunch_build" => rescue::relaunch_build(ctx, args).await,
        _ => Err(anyhow!("unknown tool {name}")),
    };
    match out {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
            "structuredContent": v,
            "isError": false,
        }),
        Err(e) => json!({
            "content": [{ "type": "text", "text": format!("{e:#}") }],
            "isError": true,
        }),
    }
}

// ---- argument helpers ----

pub fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("missing `{key}`"))
}

pub fn arg_key(args: &Value, key: &str) -> Result<Pubkey> {
    let s = arg_str(args, key)?;
    Pubkey::from_str(s).map_err(|_| anyhow!("`{key}` is not a Solana address: {s}"))
}

pub fn opt_key(args: &Value, key: &str) -> Result<Option<Pubkey>> {
    match args.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(_) => arg_key(args, key).map(Some),
    }
}

pub fn arg_u64(args: &Value, key: &str, default: Option<u64>) -> Result<u64> {
    match args.get(key) {
        Some(v) => v
            .as_u64()
            .ok_or_else(|| anyhow!("`{key}` must be a non-negative integer")),
        None => default.ok_or_else(|| anyhow!("missing `{key}`")),
    }
}

pub fn arg_send(args: &Value) -> bool {
    args.get("send").and_then(Value::as_bool).unwrap_or(false)
}
