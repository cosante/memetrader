# ADR 0001: Verified launch pool (dev-pool v2)

Status: accepted. Program builds (host + SBF, 2026-12-13); not deployed; no on-chain integration run yet.

## Decision
Extend `programs/dev-pool` (same program id, devnet only) instead of a new program:
- `Config` PDA ["config"]: admin, verifier, ecosystem_treasury, ecosystem_bps (cap 2000 = 20%), min_verified_score. `init_config` only by the program's upgrade authority (programdata check); `update_config` by admin; changes apply to NEW pools only (each pool snapshots treasury + bps).
- `VerifiedDev` PDA ["verified", dev]: written by `verify_dev` (verifier signer) after `crates/verified` off-chain checks (Superteam Earn wins, GitHub, rug record); `revoke_dev`; `check_dump` auto-revokes on forfeit.
- `initialize_pool` requires: verified, not revoked, not expired, score >= min; legacy SPL mint, mint authority None (fixed supply); freeze authority None; funds a rent reserve into the vault; moves the dev's whole balance into the escrow token account PDA ["escrow", mint] (token authority = the pool PDA).
- `deposit_fee` splits: ecosystem share -> ecosystem bucket, rest -> dev vesting (or holders after forfeit).
- `sweep_ecosystem`: permissionless, pays only `pool.ecosystem_treasury`.
- Committed tokens (2026-12-13, replaces the live-balance `check_dump`): `release_tokens(amount)` (dev) pays out at most `committed - floor` in total, counted against the committed amount, not the escrow's live balance, so topping the escrow up unlocks nothing. `exit_lock` (dev) pays out the rest and forfeits: unvested dev share and every later fee go to holders. Before vesting ends it also revokes the `VerifiedDev`; after vesting ends the dev keeps the badge and the vested bucket. No crank, no balance read: the atomic top-up-and-sell bypass is gone.
- Holder payouts: after a forfeit the verifier posts a cumulative merkle root (`post_holder_root`); it sits as pending for 24h (`math::HOLDER_ROOT_DELAY_SECS`), the admin key can drop it (`veto_holder_root`), then anyone activates it (`activate_holder_root`, or the first claim after the window). The verifier key is to be a Squads multisig on mainnet. Original rule: over (holder, cumulative lamports) from a snapshot; program caps the root total at `holder_pool_total` and only lets it rise. `claim_holder_share(cumulative, proof)` pays `cumulative - receipt.claimed`. Moving tokens between wallets after the snapshot gains nothing. Snapshots skip off-curve owners (bonding curve, AMM vaults, lockers) and the dev. Built by `crates/devpool_keeper`.
- Meteora DBC route: Superteam owns the DBC partner config (Meteora pays the partner fee to Superteam natively). The dev hands the DBC pool's creator role to PDA ["dbc-creator", mint]; `attach_dbc_pool` checks it on-chain; `harvest_dbc_fees` (permissionless) CPIs DBC `claim_creator_trading_fee` (quote/SOL only), unwraps into the vault and splits like `deposit_fee`. The PDA never signs `transfer_pool_creator`, so the creator fee stream cannot leave the anti-rug rules. Meteora's code is non-commercial-licensed: we call the deployed program and hand-encode its layout; nothing of theirs is forked or shipped (`reuse/meteora-dbc` is a local read-only reference, gitignored).
- Identity binding: `crates/verified::wallet_link` — the dev signs a claim with the wallet and posts it as `parabolic-verified.txt` in a public gist on their GitHub; the Superteam profile must link that same GitHub. `launch_gate` refuses `verify_dev` otherwise. Evidence bundle sha256 goes on-chain.

## Not done / limits
- Superteam treasury address: unknown. Must be a wallet Superteam itself confirms; until then `init_config` is not run on mainnet. Devnet uses a test key.
- LP lock: launchpads (pump.fun migration burns LP, Meteora DBC locks) handle it; not in this program.
- After DBC migrates to DAMM v2, creator fees come from the locked LP position: a `harvest_damm_v2_fees` CPI is the next step (not built).
- Base-token DBC creator fees are left unclaimed (max_base 0) by design.
- Holder roots are trusted to the verifier key for correctness of the split (the program bounds the total, not the per-holder split). Claims files are public, so anyone can recompute and check them.
- No end-to-end run against a real DBC pool yet: offsets are taken from Meteora's source and `const_assert` (416 bytes), not from a live account.
- Account layout changed: v1 devnet pools are not readable by v2. Devnet only; acceptable.

## Security review 2026-12-13 (independent reviewer)
Fixed:
- Token-2022 mints refused at initialize_pool (permanent delegate / transfer hook / confidential transfer could move or hide the committed balance). Meteora DBC SPL launches use the legacy Token program.
- settle_wsol_harvest refunds only the lamports this harvest added to the dbc-creator PDA (was: everything on the PDA).

- HIGH (fixed 2026-12-13): check_dump read a live balance, so a dev could top up, crank and sell again in one atomic transaction and never forfeit. The committed tokens are now escrowed in a program-owned token account at initialize_pool; `release_tokens` / `exit_lock` replace `check_dump` (see Decision). DevPool layout +8 bytes (`dev_token_account` -> `escrow`, `released_tokens` appended; 315 bytes).

- MEDIUM (fixed 2026-12-13, owner delegated the call): 24h dispute window + admin veto on holder roots; verifier = Squads multisig at mainnet config time. DevPool layout 363 bytes.

Decisions 2026-12-13 (owner: "you decide"): deploy the `--arch v0` build (tested bytes = deployed bytes); devnet upgrade approved; public surface = Parabolic for Claude Code (MCP server `crates/parabolic_mcp` + plugin `apps/parabolic`), domain parabolic.trade (to be acquired if Parabolic wins the Long Tail hackathon, not bought), no trading UI. Builder verification is automatic (`POST /v1/verify` in devpool-api): objective checks only, revoked wallets never re-verified.

STILL OPEN:
- Superteam treasury and DBC partner config owner: must come from Superteam.
