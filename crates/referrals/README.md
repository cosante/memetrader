# `referrals`

Venue referral/affiliate codes, official-rate flags, and attribution.
Codes come from an owner-edited `REFERRALS.toml` only — there is no
save/write method anywhere in this crate's public API (`codes.rs`).

**Re-fetch official pages before enabling a code.** See
`plans/ss-2026-11-15/research/08-referrals-and-affiliates.md` for the
per-venue rates this crate's authors found on 15 November 2026 — most
are third-party snapshots, not confirmed on the venue's own docs the
same day. `RateSource::Official` is the only source this crate (or a
future `monetization` consumer) will ever book as an expected revenue
figure; `ThirdPartyUnverified` stays visible for reference but is never
bookable (`rates.rs`).

## Never on Cosante

`@cosanteshills` (or any other Cosante-labeled surface) must never
carry a referral link. `block_cosante.rs` enforces this at the URL
level (refuses a URL that already carries a `ref`/`referral`/`via`/
`aff`/`affiliate`/`code` query parameter), and `ReferralBook::build_url`
refuses outright for `AttributionContext::Cosante` regardless of
whether a code is configured for the venue.

## Example `REFERRALS.toml`

```toml
[[codes]]
venue = "axiom"
code = "MEMETRADER"
invitee_benefit_note = "10% off fees (third-party reported, unverified)"

[codes.rate]
source = "third_party_unverified"
referrer_share_bps = 3000
```

## Out of scope

This crate does not wrap any private Axiom/Padre/Photon/BullX/Fomo API
— `axiom.rs` is a data placeholder only (a code + a not-yet-verified
rate), not an HTTP client. It never enables a monetization line
(that is `policy::MonetizationFlags`, owner-only) and never edits
`POLICY.toml` or any keystore file.
