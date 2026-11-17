# positions

Positions are the live book the daily report reads.

This crate tracks open positions (spot and perp), evaluates take-profit,
stop-loss, trailing-stop, and max-hold-timer exit conditions against the
latest mark price, and keeps a fee-aware P&L accounting (realized,
unrealized, fees, tips) for every position. It never signs, sends, or
launches anything — its one output action is handing back a typed
[`ExitIntent`], the same "shape, not an action" boundary
`types::intent`'s `TradeIntent`/`PerpIntent`/`LaunchIntent` already draw.
A strategy/lander loop decides what to actually do with that intent.

## Shape

- [`PositionManager`] (trait) / [`DefaultPositionManager`] (the one real
  impl): `open`, `add_fill`, `apply_mark`, `record_fee`, `record_tip`,
  `close`, `get`, `open_positions`, `pnl`, `evaluate_exits`.
- [`book::PositionBook`]: the in-memory open-position book, keyed by
  mint+venue (spot) or symbol+venue (perp — see `PositionKey`), with
  optional write-through to `storage::Store::put_position_snapshot` on
  every structural change (open/fill/close; never a bare mark update).
- [`tpsl::TpSl`] / [`trailing::TrailingStop`] / [`max_hold::MaxHoldPolicy`]:
  the three exit conditions, each pure and independently testable.
- [`mark::Mark`]: a venue mid/last price plus an assumed exit-fee
  basis-point haircut — every TP/SL/trailing check runs against
  [`Mark::fee_adjusted_price`], never the raw quote, so an open
  position's paper value never overstates what closing it would
  actually realize.
- [`pnl`]: realized/unrealized math, itemized by fee and tip, feeding
  [`pnl::PositionPnl::net_usd_micros`] — the one number that answers
  "did this actually make money after what it cost to trade".
- [`exits::ExitPolicy`] / [`exits::DefaultExitPolicy`]: TP/SL first,
  then trailing stop, then the max-hold timer; first match wins.
- [`perp::PerpPosition`]: the ApeX Omni perp shape next to spot, with a
  **documented, simplified** liquidation-price estimate (see that
  module's own doc comment) — never the venue's real formula.

## Two documented deviations (not hidden — same convention every other
crate in this workspace uses for one)

- **`max_hold.rs` is not actually "from policy" yet.** FP-17's own file
  tree calls it that, but `policy` (FP-06) has no max-hold-duration
  field anywhere, and `policy`'s own `lib.rs` doc comment says agents
  cannot write that crate's files. [`max_hold::MaxHoldPolicy`] is this
  crate's own small, explicit value a caller supplies per position
  today; a future owner-approved `policy` change could add a real
  field there, and this module would then just be constructed from it.
- **`rpc` is used, but narrowly.** This crate does not depend on
  `decode`/`ingest`/`simulate`, so it cannot fetch or decode a venue
  price itself — a [`mark::Mark`] is always a price the caller already
  has. The one real use of the `rpc` workspace dependency is
  [`mark::stamp_current_slot`]: fetching the current chain slot via
  `rpc::Confirmer` to stamp a mark's freshness, so a stale price can be
  told apart from a fresh one later.

## Not in scope

No instruction building, no signing, no sending, no editing
`POLICY.md`/`POLICY.toml`, no posting to X, no wrapping a private
Axiom/Padre/Photon/BullX/Fomo API. Paper/read-only throughout this
crate's own test suite — no mainnet send, no key, no coin launch.
