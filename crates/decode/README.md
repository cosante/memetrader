# `decode`

Program-aware decode of pump.fun, PumpSwap, Raydium, Meteora, and Jupiter
accounts, `emit!`'d events, and (pump.fun only) instructions. Every byte
layout in this crate was read from a real, currently-published source on
**2026-11-17** — never copied from a sniper repo, never guessed. Re-fetch
before relying on this crate for real money if it has been a while; a
program redeploy or IDL upgrade can silently change any of this.

## Re-fetching an IDL

Each decoder module's doc comment names its exact source package and
version. The general recipe this crate's own layouts were pulled with:

1. `curl -s "https://registry.npmjs.org/<package>/<version>"` → read
   `.dist.tarball`.
2. `curl -s -o pkg.tgz <tarball>` then `tar xzf pkg.tgz <path/to/idl.json>`
   (pump.fun, PumpSwap) or `<path/to/layout.ts>` (Raydium) — or, for
   Meteora's SDKs, which bundle their IDL as an embedded JS object literal
   rather than a separate JSON file, extract the `var idl_default = {...}`
   block from `dist/index.js` and convert its bare object keys to quoted
   JSON keys with a small regex before `json.loads`.
3. Anchor account/event discriminators are `sha256(b"account:<Name>")[..8]`/
   `sha256(b"event:<Name>")[..8]`. Instruction discriminators use a
   *different* namespace — `sha256(b"global:<name>")[..8]`, **not**
   `"instruction:<name>"` (a wrong first guess during this task that its
   own `tests/pump_fixtures.rs` caught before it shipped, by
   independently recomputing every discriminator constant against this
   formula and asserting it matches the hardcoded bytes). Re-fetching
   only ever needs to update a struct's *field list*, never its
   discriminator (unless the struct/instruction is renamed).
4. Raydium's AMM V4 pool has **no** discriminator — it predates Anchor
   and is read starting at byte 0. Raydium's CPMM/LaunchLab pools *are*
   Anchor accounts, but no public IDL exposing their literal Rust struct
   name was found during this task, so this crate skips their leading 8
   bytes without checking the exact discriminator value (see
   `raydium.rs`'s doc comment).
5. Program ids were cross-checked against a second independent source
   where one was available (for example Jupiter's own live
   `swap-instructions` API call, or Jupiter's `program-id-to-label` map
   confirming pump.fun's id) — this caught one wrong, from-memory Jupiter
   v6 id during this task before it shipped.

## Known gaps (typed, not silently papered over)

- **Raydium CLMM** pool state is not decoded (`raydium::decode_clmm`
  always returns `DecodeError::UnsupportedVariant`). Its reward-info
  arrays and tick-array relationship need more verification time than
  this task had budget for; registered in `DecoderRegistry` for
  filtering/identification only.
- **pump.fun `BondingCurve`**: the fetched IDL has 6 fields (41 bytes). A
  later on-chain upgrade is known to have appended a trailing `creator`
  field for some period of the program's life; `PumpCurve::decode` does
  not read it (a longer buffer still decodes successfully, just without
  a `creator`).
- **Jupiter `SwapEvent`**: the discriminator is *derived* (`sha256(b"event:
  SwapEvent")[..8]`), not read from a fetched IDL — no public Jupiter v6
  IDL was found during this task. The derivation formula itself is
  independently verified (see above); the event's exact name/field match
  to the real program was not. Re-confirm before trusting it for a real
  trade.
- **Meteora DAMM/DLMM/DBC**: `StaticParameters`/`VariableParameters`/
  `reward_infos`/the bin-array bitmap (DLMM) and `bootstrapping`/
  `partner_info`/`padding` (DAMM) are real fields this crate's own byte
  offsets correctly skip over, but does not decode into named
  sub-fields — nothing downstream needed them for a first trading
  decision.

## Fixtures

`testdata/*.bin` are hand-built, not scraped from a real mainnet account
(no privacy/secret concern either way) — every field sits at its real,
verified byte offset, with plausible placeholder values chosen by this
crate's own test-fixture generator. `tests/pump_fixtures.rs` asserts the
exact field values each one should decode to.

## Raydium CP-Swap swaps (`cp_swap.rs`)

Decodes CP-Swap's `swap_base_input` / `swap_base_output` instructions,
their 13 `Swap` accounts, and the `SwapEvent` it `emit!`s, then joins
them into `CpSwapTrade` (`trader`, `pool`, `input_mint`, `output_mint`,
amounts) with `is_sell_of(wallet, mint)` / `is_buy_of`. Source:
`raydium-io/raydium-cp-swap` (Apache-2.0) at commit
`3d69122790e97cd6aff24e8ba95940793773f58c`, files named in the module
doc. Discriminators are re-derived in `tests/cp_swap_fixtures.rs`.

`SwapEvent` is read only from CP-Swap's own log frames
(`logs::program_data_by_program`): Anchor's event discriminator has no
program in its hash, so Raydium CLMM's `SwapEvent` (and any other
program's) carries the same eight leading bytes.

**Not yet checked against a real mainnet transaction**: the test
fixtures are built from the upstream source, because the cloud machine
this was written on cannot reach a Solana RPC. Before relying on it for
a badge or claim check, decode one real CP-Swap swap from your own RPC
and compare with an explorer.
