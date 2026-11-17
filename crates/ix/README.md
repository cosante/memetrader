# `ix`

Official-program instruction builders: pump.fun, PumpSwap, Jupiter's
Swap API, Raydium (AMM V4 + LaunchLab), Meteora DLMM, compute budget,
ATA, and wSOL wrap/unwrap — composed into one unsigned `BuiltTx`.

See `plans/ss-2026-11-15/claude-tasks/fp-13-ix.md` and
`plans/ss-2026-11-15/file-tree/13-ix.md` for the full spec this crate
implements, and `plans/memetrader.md`'s 2026-11-17 FP-13 entry for what
actually shipped and what is a documented gap.

## Hard guarantee

**This crate never signs, never sends, never reads a key.** Every public
function returns `solana_sdk::instruction::Instruction`s or a `BuiltTx`
wrapping them — an unsigned message plus the list of program ids it
references, the exact shape `signer::protocol::SignRequest` needs. `ix`
does not depend on `signer`, so it has no code path that could even
accidentally reach a key. The only network calls anywhere in this crate
are read-only: `jupiter_client::JupiterClient`'s calls to Jupiter's
public quote/build API, and `ata::ensure_create_idempotent`'s optional
`getAccountInfo` existence check via `rpc::AccountFetcher`.

## Real sources, fetched 2026-11-17

- **pump.fun** (`pump_buy`/`pump_sell`/`pump_create`): npm
  `rckprtr/pumpdotfun-sdk` 1.4.2, `dist/cjs/IDL/pump-fun.json` — the same
  IDL `decode::pump`'s own doc comment names.
- **PumpSwap** (`pumpswap`): npm `@pump-fun/pump-swap-sdk` 2.2.0,
  `src/idl/pump_amm.json` — **not** the package's `dist/` bundle, which
  only contains a legacy pump.fun bonding-curve wrapper, confirmed by its
  missing `buy`/`sell`/`create_pool` instructions.
- **Jupiter** (`jupiter`/`jupiter_client`): a live call to
  `https://lite-api.jup.ag/swap/v1/quote` and
  `https://lite-api.jup.ag/swap/v1/swap-instructions` on 2026-11-17 — the
  same base/path `decode::ids::JUPITER_V6`'s doc comment already cites.
- **Raydium** (`raydium`): npm `@raydium-io/raydium-sdk-v2` 0.2.85-alpha,
  `src/raydium/liquidity/instruction.ts` (AMM V4 `swap_base_in`/
  `swap_base_out`) and `src/raydium/launchpad/instrument.ts`
  (`buyExactIn`/`sellExactIn`, discriminators from the SDK's own
  `anchorDataBuf` object) + `pda.ts` (`vault_auth_seed`,
  `__event_authority`).
- **Meteora DLMM** (`meteora`): npm `@meteora-ag/dlmm` 1.9.14,
  `dist/index.js`'s embedded `idl_default` object (same brace-matching/
  bare-key-quoting extraction `decode::meteora` already documents using
  on this exact package).
- **ATA/compute-budget/memo/wSOL** (`ata`/`budget`/`memo`/`wrap_sol`):
  `spl-associated-token-account-interface` 2.0.0, `solana-sdk` 2.3.1's
  own `compute_budget` module, `spl-memo` 7.0.0, `spl-token` 9.0.0 — all
  confirmed directly against their own real output (program ids,
  discriminator bytes) in each module's unit tests, not assumed.

## Honest, documented gaps — never a guessed byte layout

- **Raydium LaunchLab `initialize`/create** (`raydium::
  build_launchpad_create`): returns `IxError::VenueUnsupported`. The
  curve/platform-config account surface was not independently verified
  to the same confidence as `buy`/`sell` for this task, and the owner's
  standing policy (`plans/memetrader.md`, 2026-11-16) excludes any coin
  launch for now anyway.
- **Meteora DAMM swap, DBC swap and create**
  (`meteora::build_damm_swap`/`build_dbc_swap`/`build_dbc_create`):
  return `IxError::VenueUnsupported` for the same "not independently
  verified" reason; DBC `create` is additionally excluded by the
  no-coin-launch policy.
- **PumpSwap `global_config`/`protocol_fee_recipient`**
  (`pumpswap::PumpSwapContext`): caller-supplied, not derived.
  `global_config` has no PDA seed in the real IDL; `protocol_fee_
  recipient` must be one of `GlobalConfig.protocol_fee_recipients[0..8]`,
  which would need a `GlobalConfig` account decoder this crate's `decode`
  dependency does not build.
- **Meteora DLMM's optional `bin_array_bitmap_extension`/`host_fee_in`**
  (`meteora::DlmmSwapParams`): when absent, this module substitutes the
  DLMM program's own id as a placeholder — a common Anchor-client
  convention, but not independently re-confirmed against the real SDK's
  own omitted-account code path for this task.
- **pump.fun's `fee_recipient` / `Global.fee_recipient`**
  (`pump_buy`/`pump_sell`): caller-supplied. Reading it live would need
  an account fetch + `decode::PumpGlobalConfig::decode`, which this
  crate's builders deliberately do not perform themselves (fetching
  accounts is the caller's/an upstream crate's job — see `lib.rs`'s top
  doc comment).

## What composes a real transaction

`compose::build` fixes the order every caller should rely on:
`[compute budget] + [ATA create-idempotent] + [venue instructions] +
[optional memo]`. `BuiltTx::referenced_programs()` and
`BuiltTx::compile_message(blockhash)` are the two things a future
`lander`/execution crate (FP-14) needs to hand this to `signer` — `ix`
stops exactly there.
