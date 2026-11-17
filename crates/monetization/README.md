# monetization

Center of the profit map. All revenue lines in one ledger — trading
P&L, creator fees, referrals, optional paid surfaces, farms. Paid lines
are owner policy (`policy::MonetizationFlags`, edited by hand in
`POLICY.toml`), never an agent flag: this crate has no function
anywhere in its public API that can turn one on.

## One documented deviation from FP-29's own spec

FP-29 names `launch` (FP-25) as a workspace dependency; `launch`'s own
spec names `monetization` right back — a real two-crate cycle. This
crate does not depend on `launch` at all:

- `launch` itself already writes its own `"creator_fees"` *expected*
  ledger line directly via `storage::Store::append_ledger_row` (see
  `launch`'s own doc comment and `plans/memetrader.md`'s 2026-11-18
  entry).
- `monetization::creator_fees::record_claimed_fee` takes a plain
  [`ClaimedFee`] (pad label, mint, amount, tx signature, timestamp) —
  the already-confirmed facts a landed on-chain claim produces — never
  `launch::ClaimIx`.
- Both sides read and write the exact same `storage` `ledger` table.
  No second ledger, no schema change.

## Expected vs booked

Every line records an *expected* figure first (`Ledger::record_expected`,
refused outright for a flag-gated line the owner has not turned on —
see `tests/disabled_cannot_enable.rs`); only some lines ever get
*booked* as confirmed cash (`Ledger::book`):

- `trading`/`creator_fees`: recorded and booked in the same call — a
  landed fill or an already-confirmed on-chain claim has nothing left
  to merely expect.
- `referrals`: an unofficial (`referrals::RateSource::ThirdPartyUnverified`)
  rate can still be recorded as an expected figure (so a researcher's
  best-guess rate stays visible in a report) but can never be booked —
  see `tests/expected_vs_booked.rs`.
- `farm`: an airdrop/points campaign's expected value is always
  recordable; booking refuses until the caller marks it `claimable`.
- `sponsorship`/`paid_group`/`signals_sale`: gated entirely by their
  own `policy::MonetizationFlags` field, off by default.

## Cosante is not a storefront

`cosante_isolation::guard_against_cosante_storefront` refuses to
record a revenue line whose `source_context` names Cosante/@cosanteshills
for any line that would make Cosante look like a sales channel
(referrals, paid groups, copy-trade subscriptions, signal sales, public
launch promo, disclosed sponsorship) — see
`tests/cosante_not_storefront.rs`. `social`'s own `cosante.rs` enforces
the same rule independently on the posting side.

## Hard bounds

No key, signer, or kill-switch dependency anywhere in this crate — it
does not depend on `keystore`/`signer`/`kill` at all. Nothing here
sends a transaction, posts anywhere, or raises a `policy::Caps` cap.
