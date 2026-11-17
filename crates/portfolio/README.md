# portfolio

Single equity number the daily P&L and sizer share.

This crate turns whatever `positions::PositionManager` is currently
tracking into one coherent portfolio view: cash plus every position's
net P&L (realized, unrealized, after fees and tips) as a single
[`Equity`] figure; gross/net [`Exposure`] by venue and by mint; and,
once enough history has been recorded, peak-to-trough and daily
[`Drawdown`]. It never signs, sends, or launches anything — its output
is read-only state for `sizing`, `strategy`, and a future `report`
crate to consume.

## Shape

- [`PortfolioView`] (trait) / [`DefaultPortfolio`] (the one real
  impl): `equity`, `exposure`, `drawdown`, `record_equity_point`,
  `snapshot`, `targets`. Wraps an `Arc<dyn positions::PositionManager>`
  plus the small bits of state (cash balance, an in-memory equity
  history, an optional target-allocation set) that have nowhere else
  to live.
- [`equity::Equity`] / [`equity::EquityPoint`]: cash plus the sum of
  every tracked position's `positions::PositionPnl::net_usd_micros()`
  — fees and tips are never double-subtracted here, since that method
  already nets them out per position.
- [`exposure::Exposure`]: gross (absolute, risk-at-stake) and net
  (signed, direction-aware) totals, broken out by
  [`exposure::VenueExposure`] and [`exposure::MintExposure`]. Uses
  each position's fee-adjusted mark when one exists, falling back to
  its average entry price otherwise — the same conservative-marking
  convention `positions::Mark` already establishes.
- [`drawdown::Drawdown`]: worst peak-to-trough decline over an
  [`equity::EquityPoint`] series, plus how far the series' last point
  sits below its own all-time high. [`drawdown::daily_drawdown`]
  restricts that to one UTC calendar day.
- [`targets::TargetAllocations`] / [`targets::Allocation`]: an
  optional, validated (fractions in `[0, 1]`, summing to at most 1.0,
  no duplicate mint) target-allocation set a future `sizing`/
  `strategy` crate can set and read. This crate never sets one itself.
- [`snapshot::Snapshot`]: bundles equity, exposure, and (optionally)
  drawdown into one JSON record, persisted through
  `storage::Store::put_report` as a `ReportRow` with
  `kind == "portfolio_snapshot"` — the same collection that crate's own
  doc comment already calls out as meant for a future `report`/
  `promote` crate to write into.

## One documented boundary: closed positions and cash

`equity()` sums cash plus every *currently open* position's net P&L
(`positions::PositionManager::open_positions()` only ever returns open
positions, by that crate's own two-index design). This crate has no
cash ledger of its own and does not watch for positions closing, so a
closed position's realized P&L only reaches `Equity` once a caller
(a future `strategy`/`sizing`/`monetization` crate, once it exists)
moves that realized amount into `DefaultPortfolio::set_cash` itself —
the same "cash is the owner's/strategy's ledger, not this crate's" line
`positions` already draws for signing/sending. `record_fee`/
`apply_mark` on a still-open position are immediately reflected, since
that goes through `open_positions()` today.

## One documented, narrow use of `rpc`

Like `positions` before it, this crate's only real network I/O is
[`snapshot::stamp_current_slot`]: fetching the current chain slot via
`rpc::Confirmer` to stamp a snapshot's freshness. Nothing else in this
crate touches the network.

## Not in scope

No instruction building, no signing, no sending, no editing
`POLICY.md`/`POLICY.toml`, no posting to X, no wrapping a private
Axiom/Padre/Photon/BullX/Fomo API, no deciding what a target
allocation *should* be (that is `sizing`/`strategy`'s job — this crate
only validates and holds whatever target set it is handed). Paper/
read-only throughout this crate's own test suite — no mainnet send, no
key, no coin launch.
