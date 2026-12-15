# Venue research, 2026-12-15 (MEME-PARABOLIC-PUMPFUN-PARITY)

Real, live checks only — every verdict below was reproduced, not assumed. Raw evidence
referenced inline; re-run the same commands before trusting a "verified" line again.

## Fomo (fomo.so) — added to `parabolic_venues::links`, `verified: false`

The owner's brief said this was "confirmed live HTTP 200 on a real mint, 2026-12-15." Re-checked
it myself, same day, and could not reproduce that:

```
$ curl -sv --max-time 20 "https://fomo.so/solana/F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump"
...TLS handshake OK, real Let's Encrypt cert for fomo.so...
> GET /solana/F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump HTTP/1.1
* Empty reply from server
HTTP:000 size:0
```

- `fomo.so/` (root, no path) answers HTTP 200, every time.
- `/solana/<a-real-pump.fun-mint>`, `/token/<mint>`, `/about`, and a nonexistent junk path
  (`/this-path-should-not-exist-xyz`) all get the identical "Empty reply from server" (curl exit
  52), over HTTP/1.1 and HTTP/2, with and without a browser `User-Agent`, on 4 separate attempts
  minutes apart.
- That rules out a bad/delisted mint (would be a real 404, not a dropped connection) and a bot
  wall (would be 403, not a dropped connection). It looks like the site's own edge/router is
  broken for every path but `/` right now — a real, reproducible fact about fomo.so today, not a
  guess.

Shipped as `unverified("Fomo", Kind::Terminal, "https://fomo.so/solana/{mint}")` — present in
`parabolic_venue_links` output (so the real URL pattern is on record and the tool surface is
ready the moment fomo.so's own server is fixed), `verified: false` so nothing downstream treats it
as a working link. **Re-check live before ever flipping this to `true`.**

## Legend — not a Solana meme-coin terminal; flagging for the owner/next session, as asked

- `legend.fun` (HTTP 200): a car-enthusiast site ("Cars worth keeping. Worlds worth driving."),
  unrelated to crypto. Confirmed, not just named as unrelated.
- `legend.trade` (HTTP 308 -> `https://www.legend.trade/`, which *does* resolve, HTTP 200): a real,
  live product, title "Legend | Trade Anything", meta description: *"Legend is a social trading
  app for crypto, stocks, and commodities. Copy individual trades, Autocopy traders, and trade
  perpetual markets on Hyperliquid."* So "Legend" is a real brand — but it is a copy-trading /
  perpetuals app built on **Hyperliquid**, not a Solana pump.fun/meme-coin discovery terminal in
  the Axiom/J7Tracker/Fomo category the owner's vision names. No evidence found that it has any
  Solana or pump.fun integration.
- **Open question for the owner or the next session**: is `legend.trade` actually the product
  meant, just outside its most obvious use case, or is "Legend" a different, not-yet-found
  product? Not resolved here — no link added, no claim made either way.

## J7 Tracker — left with no link entry (not a fabricated `verified: false` one)

Same conclusion the prior session already reached (`crates/parabolic_venues/src/links.rs`'s own
doc comment, pre-2026-12-15): J7Tracker publishes no public per-token page; it is an app with an
account-only (JWT) API and reaches launches through Telegram/X tracking instead
(`parabolic_venues::trackers`'s wallet-import note covers the wallet side of this).

Deliberately **not** adding a `verified: false` row for it the way Fomo now has one: Fomo's row
has a real, documented URL *pattern* (`fomo.so/solana/<mint>`) that is simply broken right now —
marking that `false` is honest. J7Tracker has no URL pattern to mark false at all; inventing one
just to have a row to flag `false` would be exactly the kind of fabricated data this task was told
never to ship. Omission is the honest choice here, not an oversight.

## pump.fun on-chain IDL: real, live, and ahead of the public SDK (background for the code changes)

`rckprtr/pumpdotfun-sdk` (npm, latest published version checked 2026-12-15: still 1.4.2, unchanged
since this repo's `ix::pump_buy`/`ix::pump_create` were first written from its fetched IDL on
2026-11-17) is stale relative to the program actually deployed on devnet (program id
`6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P`, confirmed `executable: true` there). The program
publishes its own current Anchor IDL on-chain:

```
anchor idl fetch 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P --provider.cluster https://api.devnet.solana.com
```

`buy`'s real, live account list has grown from the npm SDK's 12 (and drops the `rent` sysvar that
SDK still includes) to 16: `creator_vault`, `global_volume_accumulator`,
`user_volume_accumulator`, `fee_config` and `fee_program` were added. `ix::pump_buy` (this repo)
is now fixed to match — see its own doc comment and `crates/ix/src/pump_buy.rs`'s tests. `create`
is unchanged (still matches the npm SDK's 14-account shape exactly). `fee_config`'s PDA lives
under the shared fee router program this repo already had a constant for
(`crate::ids::PUMP_SWAP_FEE_PROGRAM`, `pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ`) — confirmed by
decoding the IDL's own 32-byte `fee_config` PDA seed constant as base58, which round-trips to
pump.fun's own program id, i.e. the IDL itself says this is the right shared program.

`crates/decode/src/pump.rs`'s long-standing "known gap" (whether `BondingCurve` has a trailing
`creator: Pubkey` field, never independently confirmed) is now resolved by the same live IDL:
yes — `BondingCurve` is `{virtual_token_reserves, virtual_quote_reserves, real_token_reserves,
real_quote_reserves, token_total_supply, complete, creator, is_mayhem_mode, is_cashback_coin,
quote_mint}`. **Not changed in this task** (out of scope — `decode::pump` itself was not part of
this item, and MEME-PARABOLIC-PUMPFUN-PARITY's own instruction builders never need to read this
field back, only write it at `create` time), but worth a follow-up card: the next session can now
add the `creator`/`is_mayhem_mode`/`quote_mint` fields to `PumpCurve::decode` with a real,
confirmed offset instead of leaving them out "unconfirmed."

## Open, unresolved: `BuybackFeeRecipientMissing` blocks every `buy` with `amount/max_sol_cost > 0`

After fixing the 16-account shape above, a real devnet `buy` (inside the same transaction as
`create`, first buy 0.01 SOL) progresses much further (through the ATA creation, into the pump.fun
program itself) and then fails:

```
Program log: AnchorError thrown in programs/pump/src/sell.rs:145.
Error Code: BuybackFeeRecipientMissing. Error Number: 6062.
```

Traced as far as this task's time allowed, all real, nothing guessed into the shipped code:

- pump.fun's `Global` singleton (decoded in full, not just this repo's existing 5-field prefix
  decode) has `mayhem_mode_enabled: true`, `is_cashback_enabled: true`, `buyback_basis_points:
  1000` (10%) and 8 real, non-default `buyback_fee_recipients` pubkeys. So "buyback" is a live,
  configured, global feature on this deployment — not a quirk from a zeroed/misconfigured account.
- It is not devnet-only noise: a real **mainnet** Jupiter `swap-instructions` call for a real,
  currently-trading pump.fun mint (`F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump`) was fetched live
  and its built instruction includes exactly one of those same 8 recipients
  (`GXPFM2caqTtQYC2cJ5yJRi9VDkpsYZXzYdwYpGnLmtDL`, index 2) as an extra account alongside
  `fee_config` — so Jupiter's own integration already handles this, confirming it is required on
  real trades, not an artifact of this specific devnet program build.
- The selection rule for *which* of the 8 recipients a given buy must pass was not found. Tried,
  on live devnet, and ruled out as the rule (not as "the right account, just the wrong field"):
  mint pubkey mod 8, bonding-curve-pda mod 8, and quote-slot mod 8 all disagree with Jupiter's
  observed index 2 for its own mint. Passing that exact mainnet-observed recipient
  (`GXPFM2caqTtQYC2cJ5yJRi9VDkpsYZXzYdwYpGnLmtDL`) as a remaining account on *our* devnet buy for a
  *different* mint still failed with the identical error — so it is not "any of the 8," it is
  mint-specific (or otherwise contextual) in a way this task could not reverse-engineer from the
  outside without the program's own source.
- Passing all 8 as remaining accounts is not viable either way: the transaction grows past
  Solana's 1232-byte packet limit.

**Shipped state**: `ix::pump_buy`'s 16-account fix is real and correct (verified against the
live on-chain IDL and against Jupiter's own real traffic for the accounts it does cover);
`creator`/`fee_config`/the two volume accumulators are not in question. The 17th,
variable "which buyback recipient" account is the one piece left unresolved — flagged here
instead of shipped as a guess. A `parabolic_create_launch pad=pump_fun` with `first_buy_sol > 0`
will still fail on-chain with this exact, named error until that's solved (next step: either find
the real source of `programs/pump/src/sell.rs` to read the selection logic directly, or build a
small live probe that tries each of the 8 and keeps whichever one the simulator accepts).
`first_buy_sol=0` (and, downstream, any `parabolic_lock_launch pad=pump_fun` once a dev actually
holds a positive token balance from some other on-chain source) are both verified working; see
`docs/PLAN-parabolic-platform.md`'s Done log entry for the real devnet signature/mint evidence.
