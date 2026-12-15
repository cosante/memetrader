# Parabolic platform: from a launch lock to the dev credit record

Owner 2026-12-14: "the product is too small and shallow, make it a big, detailed application."
Main surface stays Claude Code (MCP server + plugin) and a public API; no trading terminal.
Source of product truth: `big-projects/memetrader/docs/product/PARABOLIC-VERIFIED-LAUNCHES.md`.

## What exists (branch feat/verified-launch-pool)
- On-chain: dev-pool v2 (escrow, vesting, forfeit, cumulative merkle holder claims, 24h root dispute,
  DBC + DAMM v2 + pump.fun fee harvest), deployed on devnet (v3 build, slot 532770885), config
  initialised. The pump.fun harvest has nothing to claim yet (no creator hand-off to this program
  exists for a pump.fun-pad launch) — see the Done log entry below.
- Meteora: Parabolic DBC partner config live on devnet `EmKbesHeeLybwp5n7x6x5QT4BLEdHriBWZaw6e6d9QH`.
- Client/keeper/API: devpool_client, devpool_keeper (harvest, snapshots, roots), devpool-api
  (launch read, claim proofs, POST /v1/verify), verified (score pipeline).
- MCP: 11 tools; parabolic-admin CLI. LiteSVM 9/9 incl. real graduation.

## Done log
- 2026-12-15 pump.fun creator-fee diversion signal DONE (code; not run live). Migration 0010 adds
  a sticky `ever_to_dev_pool` to `parabolic.pump_fee_routes`, and the upsert now keeps the
  latest buy's route while any buy proving the dev-pool vault sets the flag, so replay order no
  longer matters. Diverted = once proven to the dev pool, now elsewhere. When a launch flips
  into or out of that state, `store::write_tx` writes a `creator_fees_diverted` /
  `creator_fees_restored` feed item (actor = dev, item_index 3000+), which `parabolic_alerts`
  renders as a warning. `/v1/feed/verified` drops diverted launches and gains
  `creator_fee_route` (query moved to `records::verified_mints`); launch stats' `pump_fee_route`
  and dev records gain `diverted`. Covered by `tests/pump_trades_db.rs`.
- 2026-12-15 pump.fun creator hand-off DONE (code; not run live). pump.fun's `creator` is
  instruction data, so `devpool_client::pump_create` now names the dev pool's own `dbc-creator`
  PDA (`pump_fee_creator`) as a new coin's pump.fun creator in `create` itself, and a
  same-transaction first buy derives `creator_vault` from it: from the first trade, pump.fun's
  creator share accrues where `harvest_pump_fees` and the keeper claim it, then vests or forfeits
  like a DBC launch's. `parabolic_create_launch` (pad=pump_fun) returns `creator_fees` saying so,
  including that pre-lock fees wait on pump.fun and a never-locked coin never pays them out.
  Proof per launch, without trusting a BondingCurve offset: pump.fun's `buy` checks its
  `creator_vault` against `["creator-vault", curve.creator]`, so `parabolic_index::tx` reads the
  vault each successful buy names (top-level or CPI) into `parabolic.pump_fee_routes` (migration
  0009; latest buy wins) with `to_dev_pool`; `/v1/launches/{mint}/stats` gains `pump_fee_route`
  and `/v1/devs/{wallet}` launch records gain `pump_fees_to_dev_pool` + the proving signature.
  Tests: create data and first-buy vault (devpool_client), buy parsing top-level/CPI/failed and a
  layout cross-check against `ix::pump_buy` (parabolic_index), Postgres end to end incl. stale and
  reassigned routes. Not done: a devnet launch with a real buy (needs RPC, and the first buy still
  hits `BuybackFeeRecipientMissing`); launches made before this keep the dev's wallet as creator.
- 2026-12-15 #5 Claim checker page (MEM-14): `devpool-api` serves `GET /check?q=&claimed_wins=` as a
  public HTML page over the same `verified::claims::check` as `/v1/check`: search form, the summary
  ("claims N wins -> M verified"), one row per claim with its verdict and proof link. Every value is
  escaped, only `https://` proofs are linked, and a failed lookup says only that it failed. The raw
  RPC error can carry a paid endpoint's key, so `verified::claims` now cuts every URL in a
  "lookup failed" detail to scheme + host for `/v1/check` and MCP `parabolic_check_claim` too
  (`redact_urls`). 7 tests in `claims_api::tests` (one serving the route on a real socket with no
  reachable RPC) + 1 in `verified::claims`. Smoke run:
  `devpool-api` with an unreachable RPC served the form (200) and a wallet lookup with two
  "Unknown" rows. Not done: the live page with 3 real lookups needs devnet RPC and the domain.
- 2026-12-15 pump.fun-pad launches in the MCP tools DONE. `parabolic_status` gives `pad` ("dbc" or
  "pump_fun") and, for a launch with no DBC pool, a `curve` read from pump.fun's bonding-curve PDA
  (owner checked: no pump.fun-owned account, no pad claimed): graduated, raised_sol, progress_pct
  (from pump.fun's Global initial_real_token_reserves, left out when Global is unreadable),
  price_sol, market_cap_sol. `parabolic_harvest_fees` now takes a pump.fun launch too: it builds
  `devpool_client::pump_fees::build_harvest_pump_fees` against the launch's own creator vault
  (the same claim `devpool_keeper` cranks) and refuses an empty vault with the reason. 8 unit tests
  (`launch::pump_curve_tests`, `holder::pump_harvest_tests`); `cargo clippy -p parabolic_mcp
  --all-targets` clean. Not checked live: no Solana RPC from the build box. Still not done: the
  creator hand-off, so the pump.fun harvest finds fees only once it exists.
- 2026-12-15 pump.fun-pad launches: curve state, price and reconciliation DONE. `snapshot::launches`
  now reads pump.fun's bonding-curve PDA (`devpool_client::pump_create::pump_pool_pda`, owner checked)
  in the same getMultipleAccounts batch when no DBC pool is attached, decoded with `decode::PumpCurve`.
  `snapshot::curve_fields` maps either pad onto the existing columns (pump.fun: quote reserve = real
  SOL reserves, price from virtual reserves, is_migrated = curve complete; sqrt price and creator fee
  stay NULL). Migration `0008_launch_pad.sql`: `launches.pad` ('dbc' | 'pump_fun'), backfilled for DBC
  rows; dev records list it. Reconciliation `curve_quote_reserve` compares a pump.fun launch's last
  indexed TradeEvent `real_sol_reserves` with the curve account. Tests: 4 unit (`curve_tests`) and
  the Postgres test now writes the launch through `store::upsert_launch` and checks that the
  reconciliation flags a mismatch and passes once the curve agrees. Not checked live (no RPC here).
- 2026-12-15 pump.fun-pad launches in the index DONE (closes the "not traced" item in the pump.fun
  parity entry below). Traced: `snapshot::launches` reads every `DevPool` account, so a `pad=pump_fun`
  launch does land in `parabolic.launches` (dbc_pool NULL) and its mint is followed. Two real gaps
  found and fixed: (a) its curve trades were never read (only DBC `EvtSwap3` was decoded), so such a
  launch showed 0 trades / 0 volume; (b) the program's own `PumpFeesHarvested` event was not decoded.
  New `events::decode_pump_trade` (pump.fun `TradeEvent`, leading fields only, so appended fields
  still decode), read only from lines pump.fun itself logged (`tx::program_data`, the call-stack walk
  dev-pool events already used); `ParsedTx::pump`; migration `0007_pump_trades.sql` (`pump_trades`,
  view `launch_trades` over both pads, `launch_stats` counts both and pump.fun harvests);
  `records::launch_trades` returns `venue`; `platform_stats` adds pump.fun trades of launches only;
  a dev's pump.fun sell writes the same `dev_sold` feed item a DBC sell does; alerts text covers
  `pump_fees_harvested`. Tests: layout cross-checked against `decode::PumpTradeEvent` on its fixture,
  a router logging the same bytes is ignored, failed tx gives nothing, and `tests/pump_trades_db.rs`
  runs the whole write -> stats -> records -> feed path on a real Postgres 16
  (`PARABOLIC_TEST_DATABASE_URL`, skipped when unset). Not checked on a live pump.fun-pad trade:
  no devnet launch with a buy exists yet (`BuybackFeeRecipientMissing`, below).
- 2026-12-15 rescue flow for outside-rugged coins (par-rug-rescue-flow) DONE. Item 4: `claims::
  check_mint`'s own output stopped at "not launched on Parabolic" for a coin that rugged on plain
  pump.fun/DBC and never touched this program — no path existed for its holders. New
  `crates/verified/src/rescue.rs`: (a) `rug_verdict` reuses `parabolic_venues::rugcheck` +
  `funding_graph` unchanged to produce a RugCheck-backed verdict plus the creator wallet's funding
  history, naming the rugger's own wallet, its funders and their siblings
  (`rugger_linked_set`); (b) `holder_snapshot` reuses `parabolic_index::tx::parse_transaction`'s own
  pre/postTokenBalances extraction — the exact pattern `parabolic_index::ingest` runs for a tracked
  launch's holders — pointed at the outside mint's own recent signature history instead (new
  `parabolic_index`/`parabolic_venues` deps on `verified`, no cycle: neither depends back on it);
  (c) `build_relaunch`/`build_airdrop` build (never sign, never send) a new, legitimate team's lock
  (the same `devpool_client::launch::build_lock_launch` / `build_initialize_pool` every verified
  launch already uses) plus a holder airdrop capped at `devpool_client::MAX_BOUNTY_BPS` (10%, the
  same cap/math this program already applies to the dump-report bounty — a brand-new relaunch pool
  has neither `forfeited` nor a credited `holder_pool_total`, so the on-chain merkle holder-claim
  path does not apply here; a plain, auditable `system_program::transfer` list is the honest
  mechanism, not a workaround dressed up as that path), refusing any wallet `rugger_linked_set`
  names, with a reason, never a silent drop. New MCP tools (now 47, `crates/parabolic_mcp/src/
  rescue.rs`): `parabolic_rescue_check` (read) and the separate, explicitly-gated
  `parabolic_rescue_relaunch_build` (refuses without `acknowledge_unsigned=true`; re-derives the
  holder snapshot and rugger-linked set itself rather than trusting a caller-supplied list).
  **Live done-check, mainnet, read-only, real mint**: `87yVfG9MM88dga7my5BZDSDjTA7c8WRvMiwJy88Tpump`
  (found live via RugCheck's own `/v1/stats/new_tokens` + a DexScreener search for a real -99.66%
  24h pump.fun mover) — RugCheck: score 126056 (normalised 81/100), danger risks "Creator history of
  rugged tokens" and "Single holder ownership" (49.70%); creator `9VPJ6Y5LddSqKMABd4p9jHRMYNT9FGZNqCAPYkHjpsjv`
  has 279 real on-chain pump.fun bonding curves (over the gate's 25-curve scan cap, logged live),
  funded by `5F1seMKUqSNhv45f6FhB2cFmgJbk8U1avJw7M6TexUq1`; `funding.verdict: linked_serial_launcher`,
  `rugger_linked: [5F1se…, 9VPJ6…]`; holder snapshot (120 mint signatures scanned, 54 read) returned
  5 real wallet/balance pairs, including the rugger's own wallet still holding ~88.5T raw units of
  supply. Called through the real `parabolic_mcp_http` server (`POST /mcp`, session + `tools/call`),
  not a unit test. Devnet (LiteSVM, `programs/dev-pool-tests/tests/rescue_relaunch.rs`, 3 new tests):
  a clean verified wallet's relaunch lock lands on-chain exactly like any other verified launch's
  (`committed_lock_amount` escrowed, real `DevPool` read back); the airdrop builder's one transfer
  instruction for a clean holder actually lands and changes its balance, while a rugger-linked
  wallet gets no instruction at all (refused with a reason, asserted never to appear as any
  instruction's destination); `build_relaunch` end to end (lock tx + airdrop tx, two different
  signers) both land. `cargo test -p verified`: 40/40 (10 new in `rescue.rs`, incl. a fake
  `ChainSource` proving `holder_snapshot` takes the latest-slot balance per token account and sums
  correctly across an owner's accounts). `cargo test -p parabolic_mcp`: 7/7 (fixed the one
  pre-existing hardcoded "45 tools" HTTP-transport test to 47). `cargo test` in
  `programs/dev-pool-tests` (fresh `dbc.so`/`damm_v2.so`/`mpl_token_metadata.so`/`pump_fun.so`
  fixture dumps, same as every prior session): 19/19 (16 pre-existing + 3 new), `programs/dev-pool`
  v0 SBF rebuilt first. `cargo clippy -p verified -p parabolic_mcp --all-targets`: clean (only the
  pre-existing sqlx-postgres future-incompat note). `Cargo.lock` (root workspace) diff is exactly
  the 2 new `verified` dependency lines; `programs/dev-pool-tests/Cargo.lock` reverted after testing,
  same convention every prior session on this branch used.
  Not done: a live run of the gated `parabolic_rescue_relaunch_build` tool itself (needs a real
  verified "new team" wallet + an already-created coin to lock, and a funded rescue-fund wallet —
  owner/real-team steps; its builder logic is the same code the LiteSVM tests above exercise
  directly); a devnet (rather than LiteSVM) end-to-end run of the relaunch, since nothing in this
  item's scope needed a second devnet program upgrade; whether a real team ever actually uses this
  (a real-world adoption question, not a code gap).
- 2026-12-15 chapter treasury wiring (REC-chapter-treasury-wiring) DONE. A real Superteam
  chapter's `pool_wallet` can now actually receive a launch's ecosystem share, not just show in
  leaderboard math that stayed at zero. On-chain (`programs/dev-pool/src/lib.rs` +
  `state.rs`): new `TreasuryRegistration` account and `register_treasury` instruction — admin
  approves (or revokes) a treasury; `initialize_pool` now takes `ecosystem_treasury` as an
  account (was: always read from the global `Config`) and refuses any treasury that is not an
  active registration (`TreasuryNotRegistered`), so a dev can never redirect the ecosystem share
  to an unapproved wallet. `init_config`/`update_config` auto-register their own
  `ecosystem_treasury`, so the existing program default keeps working with no extra step.
  Client (`crates/devpool_client`): `build_register_treasury`, `treasury_registration_pda`,
  `TreasuryRegistrationAccount`; `LaunchTerms` gained a real `ecosystem_treasury: Pubkey` field
  (the brief's premise that this already existed as a free-form field was wrong — it did not
  exist as any kind of field before this item); `build_initialize_pool` takes it. MCP
  (`crates/parabolic_mcp/src/launch.rs::lock`, tool `parabolic_lock_launch`): looks up the dev's
  chapter membership live (`GET /v1/devs/{wallet}`, already queried elsewhere) and, when
  endorsed, defaults `ecosystem_treasury` to that chapter's `pool_wallet` (`GET
  /v1/chapters/{slug}/treasury`, new) unless the caller passes one explicitly — never silent:
  the response always names `ecosystem_treasury` and `chapter_backed`. (The brief named
  `parabolic_create_launch` for this; the real mechanism is in `parabolic_lock_launch`, where
  `initialize_pool` actually runs — corrected here, not followed blindly.) New
  `GET /v1/chapters/{slug}/treasury` (`crates/devpool_keeper/src/chapters_api.rs`): the
  chapter's `pool_wallet`, lifetime `pool_accrued_lamports` (reuses `chapters::leaderboard`'s own
  row, not a second calculation) and which launches funded it, via a `treasury()` function in
  `crates/parabolic_index/src/chapters.rs` that shares `TREASURIES_CTE` with `leaderboard`'s
  query instead of a copy-pasted join. New `docs/product/PARABOLIC-CHAPTERS.md`: what a real
  chapter lead does to opt in (multisig pool wallet, two operator CLI calls, endorse members).
  **Live done-check, devnet, all real**: deployed this program's upgrade to the live devnet
  program (`Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7`, signature
  `ufJwwwMUL1KiFMyhihoGPfwZrCFac9FFZLFrgmWS4FA6NzNvEpfP6maHCG3yXFiMpmdyW1Y3J8XXSP4ZscrD1Wh`);
  registered the existing default treasury and a fresh chapter treasury on-chain
  (`register-treasury`, signatures `4zBUsrm8Zz872HCcW5S4nByvXfrT1YD9CkZmdKkg6y6unavjEz1jHTRYvH73
  wk3wQeXSDHCfjtKBcxn7E7xnHrBu` / `2uVhCp2Eh1xnJBXX5oBdpGPKh2SHoNnBFKyzXiwyyaMe125yPPMbJkhoyEA3dWf
  3UNPSB9Ezi1PBetoKy1WvEqX5`); a real chapter `devnet-test` against a real local Postgres running
  the real indexer; joined + endorsed the operator wallet into it (signed
  `POST /v1/chapters/{join,endorse}`); ran the real `parabolic_create_launch` +
  `parabolic_lock_launch` MCP tools (through `parabolic_mcp::tools::call`, the same dispatch the
  stdio/HTTP servers use) with **no** `ecosystem_treasury` override — the lock landed
  (`cnkkXuoy3WGc6jEYNmGPVuUcv96szuic8ffCbgx9vMharrajmvuyWoskGJWSC5o2CbLsirD9wwhTXW1YaeSRt3v`) with
  `chapter_backed: {"chapter":"devnet-test"}` and `ecosystem_treasury` equal to the chapter's
  `pool_wallet`, confirmed again by `parabolic_mcp::launch::describe`. `parabolic_harvest_fees`
  moved a real 8,000-lamport Meteora DBC creator fee into `ecosystem_accrued`; after
  `parabolic-index backfill` re-indexed the chain, `GET /v1/chapters/devnet-test/treasury`
  returned `pool_accrued_lamports: 8000` with that mint in `funding_launches`, matching
  `GET /v1/chapters`'s own leaderboard number for the same chapter. `cargo test -p parabolic_index
  -p parabolic_mcp`: 22/22 pass (13 + 2 + 7, no regressions). `cargo test` in
  `programs/dev-pool-tests` (after dumping fresh mainnet fixtures, same as every prior session):
  16/16 pass (was 12/12 — 4 new tests in `tests/treasury_registration.rs`: unregistered treasury
  refused, non-admin cannot register, a registered chapter treasury lands in the pool, revoking a
  treasury refuses new launches on it). `cargo clippy --all-targets` on every touched crate:
  clean (pre-existing sqlx-postgres future-incompat note only).
  Not done: a real chapter's multisig pool wallet (this proof used a disposable devnet keypair by
  design — a real chapter should use a multisig, see the new doc §2); mainnet.
- 2026-12-15 pump.fun creator-fee harvest + consolidated dev earnings (MEME-PARABOLIC-DEV-FEE-
  CAPTURE) PARTLY DONE. New `programs/dev-pool/src/pump_fun.rs` + `harvest_pump_fees` instruction
  (`programs/dev-pool/src/lib.rs`): a permissionless crank, same shape as `harvest_dbc_fees`, that
  CPIs pump.fun's real `collect_creator_fee` (discriminator, 5-account order and its own
  "no signer required" shape read live via `anchor idl fetch
  6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P --provider.cluster https://api.devnet.solana.com`,
  not guessed) and routes the claimed SOL through the same `credit_fee` split every other fee
  uses. Client builder `crates/devpool_client/src/pump_fees.rs`; keeper crank wiring
  (`crates/devpool_keeper/src/plan.rs` new `Action::HarvestPumpFees`, `src/chain.rs` fetches the
  pump.fun creator-vault balance for any locked, non-DBC launch, `src/bin/devpool_keeper.rs` cranks
  it). **Honest limit, found while building this, not hidden**: `harvest_pump_fees` claims
  whatever is in *this program's own* `dbc-creator` PDA's pump.fun creator-vault, but
  `devpool_client::pump_create` (unchanged, out of this item's scope) sets a `pad=pump_fun`
  launch's pump.fun `creator` to **the dev's own wallet**, not to this PDA — no
  `attach_pump_pool`-equivalent hand-off exists, so this harvest has nothing real to claim for any
  launch today; it is built and tested so that whenever a future item adds that hand-off, income
  capture works immediately. Full detail: `docs/product/PARABOLIC-DEV-ECONOMICS.md` §4.
  New `crates/parabolic_index/src/records.rs::dev_record` field `lifetime_earnings_lamports`: one
  consolidated number per dev (sum across every launch row of `claimed_lamports +
  dev_claimable_at(now)`), where `total_deposited`/`claimed_lamports` per launch already existed
  but were never summed. New `docs/product/PARABOLIC-DEV-ECONOMICS.md`: real, cited pump.fun
  (dextools.io/coinmarketcap academy/theblock.co), PumpSwap (theblock.co/cryptonews) and Meteora
  DBC (docs.meteora.ag, against Parabolic's own real devnet partner config) creator-fee rates,
  plus a worked daily-volume-to-annual-income table marked modeled math, not a promise.
  **Live done-check**: new LiteSVM test `programs/dev-pool-tests/tests/pump_harvest.rs` against
  the real, deployed pump.fun program bytes (`solana program dump -u mainnet-beta
  6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P`) — a simulated creator-fee claim credits the vault
  and the dev's vesting bucket exactly like `harvest_dbc_fees` does; `cargo test` in
  `programs/dev-pool-tests`: 12/12 pass (was 11/11; the two pre-existing DBC/DAMM .so fixtures
  and the mpl-token-metadata one were also missing locally and were freshly dumped from
  mainnet-beta to get the existing suite running at all, not just the new test).
  `GET /v1/devs/{wallet}` live-verified against the real devnet dev
  `HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q` (2 real locked launches, via a real
  `parabolic-index backfill` against devnet + a local Postgres): `lifetime_earnings_lamports`
  came back `58342`, exactly matching the hand-summed total computed independently from the same
  response's `launch_records`. `cargo clippy -p dev-pool -p devpool_client -p devpool_keeper
  --all-targets`: clean (only the pre-existing sqlx-postgres future-incompat note). `cargo test -p
  devpool_client -p devpool_keeper -p parabolic_index -p parabolic_mcp`: all pass, no regressions.
  Not done: the `attach_pump_pool`-equivalent creator hand-off itself (real follow-up card, not
  invented busywork — without it this item's harvest stays inert); `parabolic_mcp` tool/CLI
  surface for `harvest_pump_fees` (out of this item's named scope, mirrors `parabolic_harvest_
  fees`'s existing DBC-only path which was also untouched).

- 2026-12-15 pump.fun launch parity (MEME-PARABOLIC-PUMPFUN-PARITY) PARTLY DONE. New
  `crates/devpool_client/src/pump_create.rs`: pump.fun `create` (+ disclosed first buy) reusing
  `ix::pump_create`/`ix::pump_buy` verbatim, then the *same* `initialize_pool` the DBC path uses —
  no DBC-specific `transfer_pool_creator`/`attach_dbc_pool` step, since pump.fun's `creator` is a
  plain data field, not an account a PDA can hold (see that module's doc comment for the full
  design). New `devpool_client::Pad::{MeteoraDbc, PumpFun}`; `parabolic_create_launch` and
  `parabolic_lock_launch` both take a new `pad` arg (default unchanged). `is_verified_launch`
  generalized (`crates/parabolic_mcp/src/launch.rs`, `crates/verified/src/devpool_status.rs`) from
  "DBC pool attached" to "`committed_lock_amount > 0` and not forfeited" — a strict superset (every
  prior DBC-verified launch stays verified; `parabolic_launches` reconfirmed live against the 2
  existing devnet launches, both still show `state: "verified"`).
  **Real bug found and fixed along the way, not part of the ask but blocking it**: `ix::pump_buy`'s
  account list (written 2026-11-17 from the npm `pumpdotfun-sdk` 1.4.2 IDL — still the latest
  published version, 2026-12-15) had drifted from the program actually deployed on devnet. Fixed
  from the program's own live, on-chain Anchor IDL (`anchor idl fetch 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P
  --provider.cluster https://api.devnet.solana.com`, not guessed): 16 accounts now, was 12
  (added `creator_vault`, `global_volume_accumulator`, `user_volume_accumulator`, `fee_config`,
  `fee_program`; dropped the `rent` sysvar the live IDL no longer has). `PumpBuyParams` gained a
  `creator` field; both callers (`crates/launch/src/pump.rs`, `devpool_client::pump_create`)
  updated. Full detail + the still-open `BuybackFeeRecipientMissing` blocker (a real,
  mainnet-confirmed-via-Jupiter pump.fun fee feature whose per-call recipient-selection rule could
  not be safely reverse-engineered — not guessed into the shipped code):
  `docs/VENUE-RESEARCH-2026-12-15.md`.
  **Live devnet done-check, real signature**: `parabolic_create_launch pad=pump_fun name="Parabolic
  Pump Launch" symbol=PRBLX first_buy_sol=0 send=true` as the real verified devnet dev
  (`HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q`) landed finalized
  (`DR8M1vcjsVfx7SnV2kPWWPbAxJ9Y16NC7eNNJn29dQexDMmC3AHV8x7bUJJGKCvXrHh93522mYjwxgebEoauLrE`,
  mint `4WzWAmv1DV2Ftj5zu11qqU2cvf45U3BXRXan7tLdkDCV`, pump pool
  `5gdddi93ALnPtp5Li3NcpWWr7WAS2XZ4UbGTzQpncnFy`, independently reconfirmed via a fresh
  `getSignatureStatuses` call: `finalized`, `err: null`). `parabolic_lock_launch` on that same mint
  then correctly reached this program's own `InitializePool` handler and failed with the honest,
  expected on-chain error (`AccountNotInitialized` on `dev_token_account` — real, because that
  launch's first buy was 0, so the dev genuinely holds no tokens yet) — proving the lock wiring
  reaches real on-chain state and enforces the real invariant, not a stub. A `send=true` run with
  `first_buy_sol > 0` was not completed end-to-end because of the `BuybackFeeRecipientMissing`
  blocker above; `cargo test -p devpool_client -p parabolic_mcp -p parabolic_venues -p ix -p launch
  -p verified`: 184/184 pass (independently reconfirmed by a checker session, 2026-12-15); `cargo
  clippy --all-targets` on all touched crates: clean (only the
  pre-existing sqlx-postgres future-incompat note).
  `parabolic_venues`: added Fomo to `links::token_links` as `verified: false` (live-checked just
  now, not the `verified: true` the brief assumed — every fomo.so path but `/` drops the
  connection; full evidence in VENUE-RESEARCH), left J7Tracker with no fabricated link entry
  (unchanged, already correct), and recorded that `legend.trade` is a real product called "Legend"
  but a Hyperliquid perps copy-trading app, not a Solana meme-coin terminal — flagged for the
  owner/next session to name the actual product, not guessed. New `docs/VERIFIED-FEED-SPEC.md`
  documents the existing, already-venue-agnostic `/v1/feed/verified` schema.
  **Not done**: the `BuybackFeeRecipientMissing` selection rule (above); confirming
  `parabolic_index` actually ingests a pump.fun `initialize_pool` event into `parabolic.launches`
  (plausible from its own doc comment — it follows the dev-pool program itself, pad-agnostic — but
  not traced through this session); an on-chain pump.fun-side creator-fee claim for this program
  (no `attach_pump_pool` equivalent exists — tokens escrow identically to DBC, the creator-fee
  stream does not yet, same as this entry's design section already says).

- 2026-12-15 ChatGPT Apps SDK + Codex MCP clients DONE (`apps/parabolic/chatgpt/`,
  `apps/parabolic/codex/config-snippet.toml`; `crates/parabolic_mcp/src/chatgpt.rs`). The owner's
  SURFACE split's second half (first half: the Streamable HTTP transport below): wires ChatGPT and
  Codex onto that transport without new trading logic. 3 of the 45 tools (`parabolic_launch`,
  `parabolic_buy`, `parabolic_dev_record`) get `_meta["openai/outputTemplate"]` in `tools/list`,
  pointing at 3 inline HTML cards served as `ui://` resources (`resources/list`/`resources/read`,
  new on `protocol::handle` — same dispatch both transports already share, so stdio, HTTP, ChatGPT and
  a Claude custom connector all see identical `_meta` and resources). Cards: verified-launch
  (`launch::describe`'s JSON), trade quote/confirm (`holder::buy`'s simulate-first result — honestly
  not a Jupiter-routed quote, since none exists in this repo, and not yet non-custodial, since `buy`
  signs with the server's own wallet; both noted in `apps/parabolic/chatgpt/README.md`), dev record
  (`parabolic_index::records::dev_record`'s JSON). Hand-written CSS on Astryx's token names/values
  (`astryx docs tokens-color`/`tokens-radius`, read 2026-12-15) since an Apps SDK widget is a
  sandboxed static HTML document, not an Astryx/React build. Codex: `config-snippet.toml`'s
  `[mcp_servers.parabolic]` schema (`url`, `bearer_token_env_var`) confirmed live against this
  machine's `codex` 0.166.0 (`codex mcp add --url` wrote the identical block; `codex mcp get`
  round-tripped `transport: streamable_http`); removed after.
  Live done-check: `cargo test -p parabolic_mcp` 7/7 (4 new in `chatgpt.rs`); `cargo clippy -p
  parabolic_mcp --all-targets` clean (same pre-existing sqlx-postgres note). Real
  `npx @modelcontextprotocol/inspector --cli` `tools/list` against a live `parabolic_mcp_http`
  instance showed all 45 tools, `_meta` on exactly the 3 named ones; `resources/list` listed the 3
  `ui://` URIs; `curl`-driven `resources/read` returned each HTML (and `-32602` for an unknown URI).
  Live devnet `parabolic_launch` (mint `6v2YHhMF…`) and `parabolic_buy` (0.01 SOL, simulate-only)
  responses hand-checked against each card's JS field reads; both HTML files parse
  (`html.parser`) and their `<script>` is valid (`node --check`). Not done / open: no pixel
  screenshot (no Chromium installed locally: `npx playwright install` needs a network fetch not run
  here); no live ChatGPT/claude.ai render or `codex exec` tool-call proof — both need the public URL
  the domain-safety entry below says is not bought yet; `codex exec` additionally failed on every
  model tried with "model not supported when using Codex with a ChatGPT account", reproduced on a
  no-tool prompt, so it is this machine's Codex account/model-gate state, unrelated to Parabolic.
- 2026-12-15 Remote MCP transport DONE (`crates/parabolic_mcp/src/transport_http.rs`, bin
  `parabolic_mcp_http` — the owner's assistants-only SURFACE decision needs this before a Claude
  custom connector or a ChatGPT Apps SDK app can reach Parabolic at all). Streamable HTTP per the MCP
  spec (2025-06-18): `POST /mcp` runs the exact same `protocol::handle` dispatch the stdio binary
  uses (no tool logic duplicated), issuing an `Mcp-Session-Id` on `initialize` and refusing an unknown
  one later; `GET /mcp` is the server-initiated SSE stream (idle pings — every Parabolic tool today is
  plain request/response); `DELETE /mcp` ends a session. Auth: bearer token via `PARABOLIC_MCP_TOKEN`
  (unset = open, logged once) as the OAuth-ready placeholder — real OAuth/dynamic client registration
  is next, once this has a public URL (owner step, documented in `apps/parabolic/README.md`). Reuses
  the workspace's already-locked axum 0.8 (`crates/api`, `crates/devpool_keeper`,
  `apps/dashboard` all depend on it already), not a new HTTP stack. `parabolic_mcp.rs` (stdio) is
  untouched, so Claude Code's existing plugin config keeps working unchanged.
  Live done-check: `cargo run -p parabolic_mcp --bin parabolic_mcp_http` on `127.0.0.1:8793`, then the
  real `npx @modelcontextprotocol/inspector --cli` did `initialize` -> `tools/list` and got back all 45
  tool names/schemas, then `tools/call parabolic_launches` returned the live devnet launches
  (3ABrgbDL…, 6v2YHhMF…) byte-identical to the same call piped into the stdio `parabolic-mcp` binary.
  Session lifecycle (issue on initialize, 404 on an unknown id, 204 on DELETE) and bearer-token
  enforcement (401 with none/wrong, 200 with the right one) verified live with curl on a second
  instance started with `PARABOLIC_MCP_TOKEN` set. `cargo test -p parabolic_mcp`: 3/3 new tests pass
  (initialize+tools/list over HTTP, unknown-session rejection, bearer enforcement without racing env
  vars). `cargo clippy -p parabolic_mcp --all-targets`: clean (only the pre-existing sqlx-postgres
  future-incompat note, unrelated). Not done: the real OAuth flow and the public URL to put it behind
  (owner steps — we don't own a domain for this yet, see the 2026-12-15 domain-safety entry below).

- 2026-12-14 #1 Indexer DONE. `crates/parabolic_index` (events, tx, store, snapshot, ingest,
  reconcile, retry; bin `parabolic-index migrate|backfill|run|reconcile|status`), migrations
  `crates/parabolic_index/migrations/0001_init.sql` + `0002_token_accounts.sql`, `rpc::history`.
  Follows the dev-pool program, the DBC partner config, each attached DBC pool and each mint;
  decodes all 16 dev-pool events + DBC EvtInitializePool/EvtSwap3/EvtCurveComplete; holders come
  from pre/postTokenBalances because public devnet refuses getProgramAccounts/getTokenLargestAccounts
  on the token program. Evidence (devnet): cold backfill 16 signatures / 11 txs in 23 s; live buy
  4Jtq9c4c… indexed 3-5 s after send, sell 2UDyvNh8… ~4 s, keeper harvest 4Lu662RV… (3,797,230
  lamports, first live keeper run) ~4 s; `parabolic-index reconcile` 8/8 exact: fees_to_dev
  3,417,507, ecosystem 379,723, curve reserve 642,692,526, holders sum = supply 1,200,000,002,327,420.
  Also: `parabolic-admin trade <mint> buy|sell` (devnet only), `build_buy_tx` / `build_sell_tx`.

- 2026-12-14 #2 Badge v1 BUILT (`crates/verified/src/badge.rs`, `earn.rs`; `GET /v1/badges/{wallet}?github=&earn=`
  in devpool-api; MCP `parabolic_badge`; CLI `parabolic-badge badge`). Binding chain wallet -(signed gist)->
  GitHub -(Earn profile link)-> Earn; every line has a proof URL; levels unverified / verified_builder / shipper /
  chapter_endorsed / rug_flag. Live: devnet dev badge lists its locked launch from chain; an unlinked wallet
  gets no Earn credit (note says why). Not done: a real Earn winner who links a wallet (owner step in REMINDERS).
- 2026-12-14 #3 Earn payout proof: one engine, master's `earn_payout.rs` (this branch's duplicate dropped in
  the merge). Finding kept: Earn never exposes winner wallets or payment txs, so matching runs only on wallets
  the dev signed for. False-match run: 20 wallets that received USDC in Aug 2024 vs scriptscrypt's 4 real wins,
  first 7 scanned (two with 43 and 5 in-window USDC credits) = 0 matches; full rerun on the merged engine logged
  in the board card.
- 2026-12-14 #5 Claim checker DONE: `crates/verified/src/claims.rs`, `GET /v1/check?q=&claimed_wins=`, MCP
  `parabolic_check_claim` (API first, local fallback says "unknown" for the verifier registry). Live devnet:
  "scriptscrypt claims 6 wins -> 4 verified" (false), verified dev wallet (score 60 + locked launch), locked
  coin 6v2YHhMF (verified), unlocked coin 24uF23Kk made on the Parabolic curve ("trades on the Parabolic curve
  but the dev never locked tokens"), outside coin ("not launched on Parabolic").
- 2026-12-14 #7 Alerts BUILT: `crates/parabolic_alerts` (format, sinks, worker; bin `parabolic-alerts
  subscribe|unsubscribe|list|run`), migration `0003_feed.sql` (feed_items outbox written in the indexer's DB
  transaction, alert_subscriptions, alert_deliveries). Filters all / dev:<wallet> / mint:<mint>; at-least-once,
  in order, paced, 429-aware. Live devnet: verified dev created 3ABrgbDL (4Ap5MpjL…) and locked it (4gBDu6TA…,
  confirmed 02:18:07) -> Telegram- and Discord-format alerts with tx + coin links delivered 02:18:15/02:18:16 to a
  local stand-in. Not done: real bot token + Discord webhook (owner step); chapter filter waits for #11.

- 2026-12-14 #6 Scheduling + countdown DONE: `crates/parabolic_index/src/schedule.rs` + `0004_schedules.sql`
  (dev signs "parabolic schedule v1", only actively verified devs, <= 30 days ahead), `POST /v1/launches/schedule`,
  `GET /v1/launches/scheduled`, MCP `parabolic_schedule_launch`; alerts loop writes `launch_countdown` feed items at
  24h / 1h / launch time (marks already past collapse into one, text uses real time left). Live: verified dev scheduled
  "Countdown Test" 90 s ahead -> alert 3 s later ("in about a minute") and "now" at the exact second (02:26:45);
  the local unverified wallet got 403.
- 2026-12-14 #12 Agent feed (API + MCP) DONE: `GET /v1/feed?after=&mint=&dev=` (cursor paging), `GET /v1/feed/verified`
  (allowlist: locked, dev active, no early exit; live = the 2 locked devnet launches, the unlocked 24uF23Kk excluded),
  MCP `parabolic_feed` (15 MCP tools now); JSON webhook sink in parabolic-alerts. Not done: the one-line agent
  policy wired into `crates/mcp_server` trading path.
- 2026-12-14 #4 Funding graph BUILT (`crates/verified/src/funding_graph.rs`, CLI `parabolic-badge funding|creator`,
  MCP `parabolic_funding_graph`): first SOL funders -> their other recipients in a +-7d window -> pump.fun launch
  history per wallet; exchange-shaped funders flagged as hubs, not expanded; every edge has its tx signature. 5 host
  tests. Live mainnet: QEPE creator EGGuvXir… resolves and flags SerialLauncherUnknown (>25 curves), but its history
  is >6000 signatures, so public RPC cannot reach its first funder (reported in `truncated`).
- 2026-12-14 #4 DONE-CHECK PASSED (live mainnet, public RPC): fresh pump.fun creator 5ER3tzBK… (first funded
  2026-11-21, already >25 curves) -> funder DjXrDzqR… (0.1 SOL, tx pQRQSsvX…) -> same funder sent 0.11 SOL to
  6sFycjBM… on 2026-11-25 (tx 2qMYrh2Q…), a serial launcher with >25 curves, and 0.1 SOL to BQqPcZWC… (2 curves).
  Verdict `linked_serial_launcher`, 66 reads, every edge signed. Raw JSON: `docs/evidence/2026-12-14-funding-graph-5ER3tz.json`.
  Known limit: funders = a wallet's FIRST transfers, so an old busy wallet (7uTT8Xi5…, >6000 sigs) does not link back.
- 2026-12-14 #8 #9 #10 BUILT + DEVNET LIVE (5be6c93): push_holder_share (keeper autopay, `--autopay`), MilestonePlan
  (set/attest/expire; claim + exit_lock vest through it), DumpReport (report/confirm/reject/execute: 24h admin veto,
  escrow burned, dev revoked, <=10% bounty). LiteSVM 12/12 on the compiled program. Devnet program upgraded slot
  532792974 (660,264 bytes, extended 140,000); live simulate of report_dump on 6v2YHhMF… OK. 20 MCP tools;
  parabolic-admin attest-milestone/confirm-dump/reject-dump/execute-dump/expire-milestones.

- 2026-12-14 Index follow-ups DONE (deee65d): the 7 milestone/dump events decode into events + feed with alert texts;
  ingest reads v1 txs (`transaction_json_any_version`); reconcile adds `holder_pool_total` (fees after forfeit + forfeit
  unvested - dump bounty + expired-milestone credits) and `holder_pool_lamports` (credited - HolderClaimed, which pushed
  payouts also emit). Live devnet: `set_milestones` on 6v2YHhMF (GwV3y7Wi..., 30% gated, 2 milestones, plan_hash
  8e0a7238...) indexed 3 s after send as feed item 10 and alerted in Telegram + Discord format; reconcile 20/20 exact.
- 2026-12-14 #11 Chapters + leaderboard + Launch Fridays DONE (deee65d, c37faf0): `0006_chapters.sql`,
  `parabolic_index::chapters`, `GET /v1/chapters|/v1/leaderboard|/v1/chapters/{slug}`, `POST /v1/chapters/join|endorse|friday`,
  CLI `chapter-add|chapters`, alert filter `chapter:<slug>`. Operator registers a chapter + lead wallet; dev signs the join,
  lead signs endorsement and the one Friday pick per week; ranked by Wilson 95% lower bound of clean-launch rate. Live devnet:
  chapter devnet-test (lead Au58AzyfQ4...), HwaSe4Lv joined + endorsed, schedule 2 picked for Fri 2026-12-18; refused:
  endorsement signed by a non-lead, a Thursday, a second pick for the same Friday. Leaderboard: 2 launches, 2 clean, score
  0.342 (Wilson for 2/2). Not done: real Superteam chapters and their treasury wallets (owner/Superteam step).
- 2026-12-14 #12 DONE: `crates/mcp_server/src/tools/verified_policy.rs` gates `propose_trade` buys on `/v1/feed/verified` when
  `MEMETRADER_PARABOLIC_VERIFIED_ONLY=1` (fail closed, sells never blocked); MCP `parabolic_agent_policy` answers allow/refuse
  per mint with the one-line policy. Live: 6v2YHhMF allow, an unlisted mint refused.
- 2026-12-14 #13 DONE (32 tools from this lane; 44 with products-f1's holder + venue tools): records API
  `/v1/devs/{wallet}`, `/v1/holders/{wallet}`, `/v1/launches/{mint}/holders|trades|stats`, `/v1/stats`; MCP community.rs
  (chapters, chapter, join, endorse, Friday pick, scheduled launches, dev record, holder positions, launch holders/trades,
  stats, agent policy); skills parabolic-holder, parabolic-chapter, parabolic-agent. Real `claude -p` (Haiku) session on
  devnet answered dev record, leaderboard + Friday pick, holder position (5.74M tokens, 0.478%) and the buy policy from tool
  data; its first run misread raw token units, fixed by display amounts in c37faf0 and whole_tokens in b4092b8.
- 2026-12-14 Venue links on the API (b4092b8): `/v1/launches/{mint}.venues` and `/v1/devs/{wallet}.venues` from
  `parabolic_venues` (devnet: explorers only). #3 false-match rerun: see the 2026-12-14 payout-check entry below.
- 2026-12-14 #13 + VENUES (products-f1, 9604f12): 8 MCP tools in `parabolic_mcp/src/holder.rs` (buy, sell,
  holder_claims, push_holder_share, harvest_fees, expire_milestones, deposit_fee, vet_mint). Live devnet: buy
  3W5nNNvA..., harvest 4htFAFaB.... New crate `crates/parabolic_venues`: venue links (pure; pump.fun/BullX/Terminal/
  Jupiter checked HTTP 200 on a live mint, GMGN from its docs, Axiom/Photon `verified:false` because of a bot wall
  and no published format; Uxento/J7Tracker have no token pages and reach launches through Telegram/X tracking);
  Jupiter + DexScreener read-only clients; `crosscheck` (dev shown vs verified dev, dev mint count >=5 = serial,
  authorities, stray pools); GMGN wallet-tracker export (documented `[{address,name,emoji}]`, max 2,000).
  `devpool_client::dbc_metadata`: Meteora DBC partner/pool metadata. Devnet partner metadata "Parabolic" created on
  config EmKbes (tx 3uhfep5J...) and read back. 4 MCP tools in `venues.rs` (44 total). Mainnet read-only:
  market_check flags pump.fun dev BEHJFjqM (57 mints). Evidence: `docs/evidence/2026-12-14-venues-*.jsonl`.
  Open: mainnet partner metadata needs the mainnet fee claimer (Superteam) to sign plus a real website/logo
  (parabolic.trade not registered yet — to be acquired if Parabolic wins the Long Tail hackathon); Jupiter shows unnamed DBC configs as `met-dbc` (getting our config named
  there is an outreach step); Axiom URL check needs a manual browser visit.

- 2026-12-14 Meteora pool naming LIVE (ccf35c7): `parabolic_create_launch` as HwaSe4Lv created mint Gw9AbL7E…, DBC pool
  HyP6ihGJ… (tx 2f8p5GDK…) and wrote VirtualPoolMetadata 3Mv53tdB… (tx 2rhr43JK…). Decoded from devnet: owner = DBC
  program dbcij3LW…, discriminator = account:VirtualPoolMetadata, pool = HyP6ihGJ…, name "Venue Test". Coin left unlocked.

- 2026-12-14 #3 payout-check stall FIXED + false-match rerun (83171a9, 254ae40). The stall had two causes: no HTTP timeouts, and
  one Aug-2024 wallet with 737 in-window USDC txs on its first page, all fetched serially from the keyless mainnet RPC,
  which 429s getTransaction (publicnode has no archive and returns null for 2025 txs). Fix: 10 s/30 s timeouts, stderr progress
  per page and per 100 txs, `--wallet-timeout-secs`, wins read once, one scan per mint over the union window,
  2-way fetch, busy cap 500 in-window txs (checked before fetching), Incomplete instead of "clean" when 20 pages
  don't reach the window, canonical ATA always scanned (closed accounts). Rerun on 20 USDC recipients from mainnet
  blocks 284000000-284000400 (2024-08-16) vs scriptscrypt's 4 wins: matches=0; 1 scanned fully, 8 too busy,
  7 incomplete, 4 timed out at 420 s. Before the fix, one of the incomplete wallets (5C1k…) was reported clean. Wallets and log:
  docs/evidence/2026-12-14-payout-check-wallets.txt, 2026-12-14-payout-check.log. Still open: a real positive match
  (a real Earn winner's signed wallet) and a false-match sample of human wallets; a keyed archive RPC would make busy wallets scannable.
- 2026-12-14 Meme-tool depth: RugCheck summary (`parabolic_venues::rugcheck`, keyless) in crosscheck/market_check
  ("danger" = warning); Jupiter organic-volume split (<10% organic on >=$1k 24h = wash/bot warning), top-10 >50%
  and dev >10% supply warnings (bc30de6); `parabolic_vet_mint` returns them as `cautions` (never flips the chain verdict,
  5836a3f). Live mainnet: pump.fun Df13mdMw…pump scores 1/100 on RugCheck (LP 100% locked) yet only 1.3% of $24.9k
  24h volume is organic. Devnet vet of 6v2YHhMF…: allow, market view n/a on devnet.

## Build order (each row = one module, real files, done-check)

| # | Module | Files | Done when |
|---|---|---|---|
| 1 | **Indexer** (Postgres): launches, trades, fee events, holders, dev records, badges | `crates/parabolic_index/` (ingest from RPC logs + getProgramAccounts backfill), `migrations/parabolic/*.sql` | devnet launch + trades appear in tables within 30 s; backfill reproduces on-chain totals exactly |
| 2 | **Badge v1** (MEM-2): wallet + Earn + X + GitHub proofs, levels (Verified Builder / Shipper / Chapter-endorsed / Rug flag), every line links its proof | `crates/verified/src/badge.rs`, API `GET /v1/badges/{wallet}`, MCP `parabolic_badge` | badge JSON for a real Earn winner lists the payout tx, profile and repo links |
| 3 | **Earn payout proof** (MEM-13): find Superteam payout wallets, match wins to on-chain USDC payouts | `crates/verified/src/earn_payouts.rs` | 3 real Earn winners matched to payout txs, 0 false matches on 20 random wallets |
| 4 | **Funding-graph rug history**: sibling wallets via pre-launch funding, all their past mints run through `risk` | `crates/verified/src/funding_graph.rs` | known serial rugger's fresh wallet is linked to its history |
| 5 | **Claim checker** (MEM-14): handle / wallet / coin -> which claims are real | API `GET /v1/check?q=`, MCP `parabolic_check_claim` | "claims N wins -> M verified" output for real handles |
| 6 | **Launch scheduling + countdown**: dev schedules, followers get 24h/1h/now | API `POST /v1/launches/schedule`, MCP `parabolic_schedule_launch` | scheduled devnet launch fires alerts at all three marks |
| 7 | **Alerts** (MEM-15): Telegram bot + channel, Discord webhooks per chapter, follow dev/chapter, transparency feed (fee claims, unlocks, dumps, holder payouts) | reuse `crates/notify`, `crates/telebot`; `crates/parabolic_alerts/` | devnet launch -> Telegram + Discord message with proof links in < 60 s |
| 8 | **Holder auto-pay**: keeper pushes forfeit payouts to holders instead of waiting for claims | `crates/devpool_keeper/src/autopay.rs` (uses claim_holder_share permissionless-for-holder? needs program ix `push_holder_share`) + program change | forfeited devnet launch: every snapshot holder paid without signing |
| 9 | **Release-gated vesting** (Phase 2 #2): part of vesting unlocks on a verified GitHub release / live deploy, attested by the verifier | program: `attest_milestone`, state milestones; MCP `parabolic_milestones` | LiteSVM: unlock blocked until attestation, then claimable |
| 10 | **Rug bounty**: whoever proves a dump gets a cut of the forfeit | program: `report_dump` with proof (escrow already makes most dumps impossible; covers sibling-wallet dumps) | LiteSVM bounty paid once, second report refused |
| 11 | **Chapter pools + leaderboard + Launch Fridays** (MEM-8) | API `GET /v1/chapters`, `/v1/leaderboard`; Superteam pool page data | leaderboard ranks chapters by clean-launch rate from indexer data |
| 12 | **Agent policy feed**: `parabolic.feed(verified)` + webhook + one-line policy for trading agents | API `GET /v1/feed`, webhooks, MCP `parabolic_feed`, `crates/mcp_server` tool | an agent config refusing unverified mints is shown working against the feed |
| 13 | **MCP surface to ~30 tools** across builder, holder, chapter, agent roles; plugin skills per role | `crates/parabolic_mcp/src/*`, `apps/parabolic/skills/*` | `claude -p` session runs the full builder flow and the holder flow on devnet |

Rules: anonymous public side; devnet only until Superteam config; no paid placement;
no admin withdraw; every number on a badge links to proof.
