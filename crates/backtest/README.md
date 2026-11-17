# backtest

Replay and backtest of strategies and alphas on stored or fixture
ticks, fee-aware. A research tool; not a reason to delay the full
product build.

- `Tick`/`load_ticks_jsonl` (`lib.rs`) load a public-shaped tick
  fixture (see `testdata/ticks_small.jsonl`).
- `Replay` decides a side per bar; `EngineReplay` (`lib.rs`) is the
  real adapter that runs an actual `strategy::Strategy::evaluate`
  against a minimal, paper-only `strategy::StrategyContext` built
  fresh each bar — this is what makes a replay a replay "through the
  engine", not a hand-rolled price rule.
- `CostModel` (`cost.rs`) is the one place a round-trip fee/tip/impact
  cost gets subtracted from a raw return; `DefaultBacktester` never
  skips it.
- `WalkForward`/`Fold` (`walk.rs`) re-export `walkfwd`'s canonical
  fold-splitting type — see `plans/memetrader.md`'s 2026-11-17 design
  note for why this crate does not define its own copy.
- `PaperLedger` (`paper.rs`) records cost-adjusted trade returns in
  order; `BacktestReport` (`report.rs`) turns them into trade count,
  total return, a Sharpe-like ratio, and max drawdown.

No real send, no key, no signing anywhere in this crate.
