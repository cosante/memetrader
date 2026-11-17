# social

Posting loop for @cosanteshills and other owner-allowlisted accounts,
with an independence linter. **Cosante is not a storefront for
memetrader or the portfolio** — nothing in this crate lets a Cosante
draft mention the owner's identity, another owner-operated account, a
portfolio product, or carry a referral-style URL. `monetization`'s own
`cosante_isolation` module enforces the same rule independently on the
ledger-attribution side.

## Draft-only, structurally

This crate has **no HTTP/network client dependency anywhere** —
`Cargo.toml` names no `reqwest`/`tokio-tungstenite`/similar crate.
`Poster::execute_post` is real code: it re-lints, re-labels, persists
the draft, and computes a `would_post` flag from `types::Mode` and
`policy::MonetizationFlags::share_calls_publicly_enabled`. But
`DraftPost::posted` never becomes `true` anywhere in this crate's code
— there is no path to a real X/Telegram/Cosante API, live mode or not.
Per this session's own hard rule ("No outbound posting"), that boundary
is structural, not a default waiting to be flipped.

## The linter

`linter::PhraseUrlLinter` is a generic phrase/URL-param engine;
`cosante::cosante_linter` configures one specific instance covering:

- **Identity leaks** — the owner's name, etc.
  (this session's own ANONYMITY RULE).
- **Other-product mentions** — every name in `accounts::OTHER_PRODUCT_NAMES`
  (memetrader itself, ...).
- **Paid-pitch / coordinated-buy / guaranteed-profit phrases** — "join
  my group", "buy now", "we all buy", "guaranteed profit", etc.
- **Referral-style URLs** — any URL carrying a `ref=`/`referral=`/
  `via=`/`aff=`/`affiliate=`/`code=` query parameter.

A non-Cosante allowlisted account only has the identity-leak subset
applied (it is not bound by Cosante's independence rules, but the
owner's identity still must never leak from any memetrader-operated
account).

## Draft storage

`drafts.rs` persists a `DraftPost` as a `storage::ReportRow` (`kind =
"social_draft"`) rather than adding a ninth table to `storage`'s
already-tested schema — the same convention `referrals`/`promote`
already established for a new logical record type.

## Hard bounds

No key, signer, or kill-switch dependency anywhere in this crate.
