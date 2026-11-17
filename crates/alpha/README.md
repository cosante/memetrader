# alpha

Alpha research: feature building, label generation, experiment tracking,
and published alpha candidates for the `strategy` engine.

This is the research loop the agents run continuously — build features
(`features/`), build fee-aware forward-return labels (`labels.rs`), join
them into a frozen dataset (`dataset.rs`), score the dataset with an
`AlphaModel` and compute its walk-forward information coefficient
(`experiments.rs`, `ic.rs`, using the shared `walkfwd` crate for the fold
split), run a leakage check (`leakage.rs`), and only then `publish` a
passing `AlphaCandidate` (`publish.rs`) for `strategy::promoted` to wrap
as a runnable strategy. Winners go to `promote`; nothing here signs,
sends, or launches anything.

## Why this crate depends on `walkfwd`, not `backtest`

An earlier version of this plan had `alpha` depend directly on
`backtest` for one type (`WalkForward`), which closed a three-crate
cycle: `alpha -> backtest -> strategy -> alpha`. `walkfwd` is the fix —
a tiny, dependency-free, no-I/O crate lower in the graph that both
`alpha::ic` and `backtest::walk` depend on instead, so there is one
canonical fold-splitting implementation and no cycle. See
`plans/memetrader.md`'s 2026-11-17 design note for the full trace.

## Boundaries

- No key, signer, or kill-switch dependency anywhere in this crate.
- `features::social` never sees raw post text — only an already-scored
  numeric input. Real text scoring is `signals::score`'s job (FP-26),
  which depends on this crate, not the other way around.
- `publish::publish` refuses — never warns — a candidate below the
  owner-set IC floor, when one is configured.
