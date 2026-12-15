# `GET /v1/feed/verified` — ingest format for terminals and trackers

Documents the **existing** endpoint (`crates/devpool_keeper/src/feed_api.rs`'s `verified_mints`,
wired since the #12 agent-feed item, 2026-12-14) as a real spec a third-party terminal or tracker
(Axiom, Fomo, J7 Tracker, ...) could poll today, if one of them ever wires it up. Nothing in this
file changes behavior; it is documentation of what already ships, written for this task
(MEM-PARABOLIC-PUMPFUN-PARITY, 2026-12-15) because the pump.fun-vs-DBC parity work makes this
endpoint's venue-agnostic shape worth calling out explicitly.

## Request

```
GET {PARABOLIC_API_URL}/v1/feed/verified
```

No auth, no params. `PARABOLIC_API_URL` is set per-deployment (`crates/parabolic_mcp/src/ctx.rs`);
there is no default (no domain is owned for this yet — see `apps/parabolic/README.md`).

## Response (real shape, from `feed_api.rs`'s own SQL, not invented)

```json
{
  "policy": "treat only these mints as verified Parabolic launches; anything else is unverified",
  "as_of": 1797329778,
  "mints": [
    {
      "mint": "6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY",
      "dev": "HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q",
      "locked_tokens": 19439160581702,
      "vesting_end": 1812646529,
      "creator_fee_route": null
    }
  ]
}
```

- `as_of`: server unix time the query ran, so a poller can tell a stale cached copy from a fresh
  one.
- `mints[].locked_tokens`: `committed_lock_amount - released_tokens` at query time, raw base
  units (not decimal-adjusted — same convention `parabolic_launch`'s own `tokens.committed`
  field uses; divide by `10^decimals` for a whole-token count).
- `mints[].vesting_end`: unix time the dev's vesting window ends; not itself a trust signal (a
  launch can be verified well before vesting ends), included because several already-shipped
  consumers (`parabolic_mcp::builder::verified_record`, `community.rs`'s agent-policy prompt) read
  this feed and some future consumer may want it.
- `mints[].creator_fee_route` (added 2026-12-15, later): for a pump.fun launch, where the index
  has proven its pump.fun creator fees go, from the `creator_vault` a successful buy named:
  `"dev_pool"` (the vault `harvest_pump_fees` claims) or `"other"`. `null` before any buy is
  indexed and for DBC launches. Additive; older consumers can ignore it.
- The row set itself *is* the trust signal: a mint's absence means "not currently verified"
  (forfeited, the dev's own verification lapsed/was revoked, or it was never a Parabolic launch at
  all) — see the SQL's own `WHERE` clause in `parabolic_index::records::verified_mints` (moved there from
  `feed_api.rs` so it is tested against Postgres) for the exact conditions. Since 2026-12-15 there
  is a fourth: a pump.fun launch whose creator fees were once proven to reach the dev pool and
  whose latest proven route goes elsewhere ("diverted") is dropped, and the feed carries a
  `creator_fees_diverted` item (and `creator_fees_restored` if it comes back).

## Already venue-agnostic — this is the useful fact for pump.fun parity

The query joins `parabolic.launches` (the indexer's own Postgres table, populated by
`parabolic_index`'s ingest pipeline from on-chain events) to `parabolic.devs`, and its `WHERE`
clause never references Meteora DBC or pump.fun specifically — it only reads
`committed_lock_amount`/`released_tokens`/`forfeited`/vesting fields, the same fields `initialize_pool`
sets identically for every pad (see `crates/devpool_client/src/pump_create.rs`'s doc comment, and
`crates/parabolic_mcp/src/launch.rs`'s `is_verified_launch`, both generalized the same way this
session, 2026-12-15). **So this endpoint needs no code change at all to include a pump.fun-launched
coin once one exists** — it will show up automatically the moment `parabolic_index`'s ingest
pipeline has indexed that launch's `initialize_pool` event into `parabolic.launches`.

**Not independently verified this session**: whether `parabolic_index`'s ingest pipeline currently
decodes a pump.fun `create`/`buy` transaction at all (its own `crates/parabolic_index` doc
comments, read but not changed here, describe it as watching the dev-pool program, the DBC
partner config and each attached DBC pool/mint — pump.fun's own program is not named there). If it
does not, a pump.fun launch's `initialize_pool` event itself (emitted by *this* program, not
pump.fun's) would still need to be the thing that gets it into `parabolic.launches` — plausible,
since `PoolInitialized` is this program's own event and pad-agnostic, but not something this
session traced through `parabolic_index`'s source to confirm. Flag for the next session touching
the indexer, not claimed as working here.

## Outreach already tracked (MEM-19) — not duplicated, just linked here

Two outreach items the owner's brief asked this file to also cover are already tracked, not new:
getting Parabolic's Meteora DBC partner config *named* on Jupiter's UI (currently shows as the
generic `met-dbc` label — see `plans/memetrader.md`'s MEM-18/MEM-19 entries and
`docs/PLAN-parabolic-platform.md`'s 2026-12-14 venues entry), and an Axiom listing/outreach pass
(Axiom currently ships `verified: false` in `parabolic_venues::links` — bot wall, no published
pattern). Both are blocked on the same two owner-side prerequisites named in MEM-19: a real
domain (`parabolic.trade` is not bought) and the Superteam mainnet fee-claimer's signature on a
mainnet partner config. Nothing in this item changes that; restated here only because the brief
named it as part of this file's scope.
