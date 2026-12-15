# Parabolic chapters: how a real Superteam chapter opts in

Status: reference doc, 2026-12-15 (chapter-treasury wiring). Outreach material for a chapter
lead, not code — pairs with `crates/parabolic_index/src/chapters.rs` (the trust model and the
leaderboard) and the on-chain treasury-registration this item added
(`programs/dev-pool/src/lib.rs`: `register_treasury`, `TreasuryRegistration`). Devnet-proven
end to end (see §4) on 2026-12-15; not yet run for a real Superteam chapter on mainnet.

## 1. What "backing a launch" means here

A Parabolic launch pays a fixed ecosystem share (today 10%, `Config.ecosystem_bps`) of every
creator fee it earns into one wallet — "the ecosystem treasury." Until this item, that wallet
was always the single program-wide default, so a chapter's own wallet never actually received
anything, no matter how many members it endorsed; the chapter leaderboard's
`pool_accrued_lamports` column existed but could only ever read zero.

As of this item: when a launch's dev is an **endorsed member** of a chapter that has a
**registered `pool_wallet`**, `parabolic_lock_launch` defaults that launch's ecosystem share to
the chapter's wallet instead of the program default — automatically, with no extra step from the
dev, and never silently: the dev can always pass an explicit `ecosystem_treasury` to opt out, and
the tool's response always names which wallet was used and why (`chapter_backed`). This is real
money moving to the chapter, from every clean launch its endorsed members ship, for as long as
those launches keep trading.

## 2. What a chapter lead actually does to opt in

Three things, none of them code:

1. **Pick (or create) the chapter's pool wallet.** This should be a **multisig**, not a single
   signer — it is going to receive real SOL on an ongoing basis from every endorsed member's
   launch. A Squads multisig (or equivalent) with the chapter's regional leads as signers is the
   expected shape; a single hot wallet is not recommended for anything beyond a devnet test.
2. **Tell the Parabolic operator the chapter's slug, name, lead wallet and pool wallet.** The
   operator runs two commands (CLI only — there is no public "create a chapter" route, by
   design: chapters are an operator-curated trust relationship, not self-serve):
   - `parabolic-index chapter-add <slug> "<Chapter Name>" --lead <lead_wallet> --pool <pool_wallet>`
     (off-chain: creates the chapter row and its leaderboard entry)
   - `parabolic-admin register-treasury --treasury <pool_wallet> --send`
     (on-chain: the step that actually lets a launch's `ecosystem_treasury` point at this
     wallet — without it, the program refuses with `TreasuryNotRegistered`)
3. **Endorse members.** Each dev first joins with their own signed `POST /v1/chapters/join`
   (any wallet can ask to join any chapter — that part is self-serve); only an endorsement,
   signed by the chapter's lead wallet (`POST /v1/chapters/endorse`), makes a member's launches
   chapter-backed. An unendorsed member's launches still use the program default, exactly as
   before.

Nothing above needs this program to trust the chapter beyond the one `register_treasury` call —
the operator approves the wallet once, on-chain, the same way `init_config`/`update_config`
approve the program's own default treasury.

## 3. What the chapter sees

- `GET /v1/chapters` (or `/v1/leaderboard`): every chapter ranked by the Wilson 95% lower bound
  of its clean-launch rate, with `pool_accrued_lamports` — the real lifetime ecosystem share
  credited to the chapter's wallet so far.
- `GET /v1/chapters/{slug}/treasury` (new, this item): the same `pool_accrued_lamports` number,
  plus which specific launches (mint, dev, lamports) funded it — what a chapter lead checks
  before trusting the leaderboard number, and what `parabolic_mcp` itself reads to decide a
  launch's default.
- `GET /v1/chapters/{slug}`: the chapter's members, with their join/endorse signatures, and its
  Launch Friday picks (plan #11's weekly slot).

## 4. Devnet proof (this item, 2026-12-15)

Real transactions against the live devnet program (`Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7`,
upgraded for this item — signature
`ufJwwwMUL1KiFMyhihoGPfwZrCFac9FFZLFrgmWS4FA6NzNvEpfP6maHCG3yXFiMpmdyW1Y3J8XXSP4ZscrD1Wh`), a real
local Postgres running the real indexer and `devpool-api`, and a real chapter (`devnet-test`,
lead `DJX1GUwLxcLmJ8JosaKvosEy7A69BAcVddKosxonMGe5`, pool wallet
`2L4V79iidkRdRcnhYzwSoierFcDbUdFUQ8jQxE7Uh8CN`, registered on-chain via `register_treasury`,
signature `2uVhCp2Eh1xnJBXX5oBdpGPKh2SHoNnBFKyzXiwyyaMe125yPPMbJkhoyEA3dWf3UNPSB9Ezi1PBetoKy1WvEqX5`):

- The operator wallet (`JCRpDdzG9ixw5uSfioH7Ur1reLaXDCQQJh4MhancAETK`) joined `devnet-test`
  (signed `POST /v1/chapters/join`) and was endorsed by the chapter's lead key (signed
  `POST /v1/chapters/endorse`) — `GET /v1/devs/{wallet}` then showed
  `"chapter": {"chapter": "devnet-test", "endorsed": true, ...}`.
- `parabolic_create_launch` (pad=meteora_dbc, first_buy_sol=0.02, mint
  `BkR6xC5b2RxmsVEFxdiMCHPRtyBoRZ4rpiM9VUZgMZM`) then `parabolic_lock_launch` with **no**
  `ecosystem_treasury` argument: the tool's own response showed
  `"chapter_backed": {"chapter": "devnet-test"}` and `"ecosystem_treasury":
  "2L4V79iidkRdRcnhYzwSoierFcDbUdFUQ8jQxE7Uh8CN"` — the chapter's own pool wallet, read back
  live, not asserted. `parabolic_mcp::launch::describe` (the `parabolic_launch` tool) confirmed
  the same on-chain value afterward in `ecosystem.treasury`.
- `parabolic_harvest_fees` moved the launch's real Meteora DBC creator fee (8,000 lamports) into
  `ecosystem_accrued`. After `parabolic-index backfill` re-indexed the chain,
  `GET /v1/chapters/devnet-test/treasury` returned `"pool_accrued_lamports": 8000` with that
  exact mint in `funding_launches` — matching `GET /v1/chapters`' own leaderboard number for the
  same chapter, not a second, disagreeing calculation.

Not yet done: a real chapter's multisig pool wallet (this proof used a disposable devnet keypair,
correctly — see §2's multisig recommendation for the real thing); a public, self-serve
"register my chapter" flow (deliberately absent — see §2's trust-model note); mainnet.
